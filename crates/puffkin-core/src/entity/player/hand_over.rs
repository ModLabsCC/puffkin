use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use puffkin_data::{loaded_tags, packet::CURRENT_MC_VERSION, tag::RegistryKey};
use puffkin_inventory::screen_handler::ScreenHandler;
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::{
    BosseventAction, CBossEvent, CGameEvent, CItemCooldown, CPlayClearDialog, CPlayerInfoUpdate,
    CPostEffects, CRemoveEntities, CRemoveMobEffect, CRemovePlayerInfo, CSetCamera,
    CSetChunkCacheRadius, CSetEntityMetadata, CSetSimulationDistance, CTabList, CUnloadChunk,
    CUpdateAdvancements, CUpdateAttributes, CUpdateRegistryTags, CUpdateTagsPlay, CWaypoint,
    GameEvent, Player as PlayerInfo, PlayerAction, PlayerInfoFlags,
};
use puffkin_protocol::java::server::play::SPlayerInput;
use puffkin_protocol::{ClientPacket, RawPacket};
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
use puffkin_util::text::TextComponent;

use super::{ChatSession, CustomScoreboard, MessageCache, Player};
use crate::entity::EntityBase;
use crate::entity::attributes::{java_property, send_attribute_updates_for_living};
use crate::entity::living::attributes_by_id;
use crate::net::java::{
    JavaClient,
    hand_over::{PlaySession, ShownWorld},
};
use crate::server::Server;
use crate::world::mob_displays::display_ids;

/// Clients only handle a few light updates per frame, but all of them once this many wait: see
/// `ClientLevel.pollLightUpdates`.
const LIGHT_UPDATES_AT_ONCE: usize = 1000;
/// A chunk coordinate outside of every world, for unloads that only count as light updates.
const NO_CHUNK: i32 = 2_000_000;

impl Player {
    /// Takes over what the client knows from the previous process or server. Replaces the login
    /// packet of a new player, after which the client would rebuild its world.
    pub(crate) fn continue_play_session(
        &self,
        client: &JavaClient,
        server: &Server,
        session: &PlaySession,
    ) {
        for packet in &session.cleanup {
            client.try_enqueue_packet(Bytes::copy_from_slice(packet));
        }
        let config = &server.advanced_config.networking.java;
        client.try_send_packet(&CSetChunkCacheRadius::new(
            config.view_distance.get().into(),
        ));
        client.try_send_packet(&CSetSimulationDistance::new(
            config.simulation_distance.get().into(),
        ));

        self.teleport_id_count
            .store(session.last_teleport_id, Ordering::Relaxed);
        self.last_input.store(session.input, Ordering::Relaxed);
        self.get_entity()
            .set_sneaking(session.input & SPlayerInput::SNEAK != 0);
        self.living_entity.set_sprinting(session.sprinting);
        if session.shown_world.is_some() {
            self.replace_shown_world(client, server, session);
            return;
        }

        // The client keeps these chunks until it gets them again, so entities can already be
        // shown in them.
        let mut chunk_sender = self
            .chunk_sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for &(x, z) in &session.chunks {
            chunk_sender.mark_sent_out_of_band(Vector2::new(x, z));
        }
        drop(chunk_sender);

        *self
            .awaiting_teleport
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = session
            .awaiting_teleport
            .map(|(id, [x, y, z])| (id.into(), Vector3::new(x, y, z)));

        self.set_client_loaded(true);
    }

    /// Makes room for another world in the one that the client shows, and sends what it otherwise
    /// only learns when it joins.
    fn replace_shown_world(&self, client: &JavaClient, server: &Server, session: &PlaySession) {
        if session.wants_tags {
            let tags = loaded_tags::snapshot();
            client.describe_blocks_again();
            client.try_send_packet(&CUpdateTagsPlay::new(&tags));
        }
        client.send_server_identity(server);
        client.try_send_packet(&CGameEvent::new(
            GameEvent::ChangeGameMode,
            f32::from(self.gamemode.load() as u8),
        ));
        self.world().send_client_game_rules(self);
        self.is_changing_dimension.store(true, Ordering::Relaxed);
    }

    /// Removes the other world that the client still shows. Until the client is somewhere else, the
    /// player falls through it.
    pub(crate) fn unload_shown_world(client: &JavaClient, session: &PlaySession) {
        for &(x, z) in &session.chunks {
            client.try_send_packet(&CUnloadChunk::new(x, z));
        }
        // The light of the new chunks waits behind the removal of the old one, and until then they are
        // dark
        if let Ok(unload) = JavaClient::encode_packet(&CUnloadChunk::new(NO_CHUNK, NO_CHUNK)) {
            for _ in 0..LIGHT_UPDATES_AT_ONCE {
                client.try_enqueue_packet_data_unobserved(unload.clone());
            }
        }
    }

    /// Prepares the client for a new world without the configuration phase.
    pub(crate) async fn start_over(&self, client: &JavaClient, session: &PlaySession) {
        // The login packet overtakes everything that is only queued
        for packet in &session.cleanup {
            client.send_packet_now(Bytes::copy_from_slice(packet)).await;
        }
        // Confirmations of older teleports can still arrive
        self.teleport_id_count
            .store(session.last_teleport_id, Ordering::Relaxed);
    }

    /// Replaces the client's own metadata and attributes, which may hold values from the previous
    /// process or server, then handles the packets that arrived there last.
    pub(crate) fn finish_resuming(
        &self,
        client: &JavaClient,
        server: &Server,
        session: PlaySession,
    ) {
        if session.starts_over {
            self.take_over_inbound(session.inbound);
            return;
        }
        let entity = self.get_entity();
        if let Some(metadata) = entity
            .synched_data
            .get_all_values_for_version(&CURRENT_MC_VERSION)
        {
            client.try_send_packet(&CSetEntityMetadata::new(entity.entity_id.into(), metadata));
        }
        let attributes = self
            .living_entity
            .attributes
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .filter_map(|id| attributes_by_id(*id).cloned())
            .collect();
        send_attribute_updates_for_living(&self.living_entity, attributes);

        // A client sends its chat key only once.
        let chat = self
            .chat_session
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .init_chat();
        if chat.is_some() {
            server.broadcast_player_info(&CPlayerInfoUpdate::new(
                PlayerInfoFlags::INITIALIZE_CHAT.bits(),
                &[PlayerInfo {
                    uuid: self.gameprofile.id,
                    actions: &[PlayerAction::InitializeChat(chat)],
                }],
            ));
        }
        self.take_over_inbound(session.inbound);
    }

    fn take_over_inbound(&self, packets: Vec<(i32, Vec<u8>)>) {
        for (id, payload) in packets {
            self.inbound_packets.push(RawPacket {
                id,
                payload: payload.into(),
            });
        }
    }
}

fn encode<P: ClientPacket>(packet: &P) -> Option<Vec<u8>> {
    JavaClient::encode_packet(packet)
        .ok()
        .map(|packet| packet.to_vec())
}

impl Player {
    /// Ends what cannot continue in the next process or on another server.
    pub(crate) fn end_play_session(&self, client: &JavaClient) {
        if self.sleeping_since.load().is_some() {
            self.stop_sleep_in_bed(true, false);
        }
        if self.has_open_container() {
            self.close_handled_screen();
        }
        // Returns the items on the cursor and in the crafting grid.
        self.player_screen_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .on_closed(self);
        self.send_block_change_ack(client);
    }

    /// Describes what the client shows. `None` if the player has to join again there, with a loading
    /// screen.
    pub(crate) fn play_session(
        &self,
        client: &JavaClient,
        server: &Server,
        for_other_server: bool,
    ) -> Option<PlaySession> {
        let world = self.world();
        if self.living_entity.is_dead_or_dying()
            || !self.has_client_loaded()
            || self.is_changing_dimension.load(Ordering::Relaxed)
            || !client.can_stay_in_game()
            || world.get_player_by_uuid(self.gameprofile.id).is_none()
        {
            return None;
        }

        let mut cleanup = self.client_cleanup(client, server);
        if for_other_server {
            self.clean_up_own_state(&mut cleanup);
        }
        let awaiting_teleport = self
            .awaiting_teleport
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|(id, position)| (id.0, [position.x, position.y, position.z]));
        Some(PlaySession {
            entity_id: self.entity_id(),
            cleanup,
            chunks: (self.chunk_sender.lock())
                .unwrap_or_else(PoisonError::into_inner)
                .sent_chunks()
                .map(|chunk| (chunk.x, chunk.y))
                .collect(),
            inbound: Vec::new(),
            last_teleport_id: self.teleport_id_count.load(Ordering::Relaxed),
            awaiting_teleport,
            input: self.last_input.load(Ordering::Relaxed),
            sprinting: self.get_entity().is_sprinting(),
            chat_session: ChatSession::default(),
            message_cache: MessageCache::default(),
            voice_chat: server
                .voice_chat
                .get()
                .is_some_and(|voice_chat| voice_chat.is_compatible(self.gameprofile.id)),
            shown_world: for_other_server.then(|| ShownWorld::of(server, &world)),
            shown_dimension: None,
            wants_tags: false,
            starts_over: false,
        })
    }

    /// Adds what can still change until the player's tasks have ended.
    pub(crate) fn finish_play_session(&self, session: &mut PlaySession) {
        while let Some(packet) = self.inbound_packets.pop() {
            session.inbound.push((packet.id, packet.payload.to_vec()));
        }
        session.chat_session = std::mem::take(
            &mut *self
                .chat_session
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        session.message_cache = std::mem::take(
            &mut *self
                .signature_cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    fn client_cleanup(&self, client: &JavaClient, server: &Server) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        let raw = client.raw_traces();

        let own_id = self.entity_id();
        let mut entities = Vec::new();
        let mut teams = Vec::new();
        self.world()
            .entity_tracker
            .for_each_entity_tracked_by(self, |entity| {
                let id = entity.get_entity().entity_id;
                if id != own_id {
                    let shown = entity.shown_as();
                    entities.extend(shown.ids.iter().copied().map(VarInt));
                    entities.extend(display_ids(entity.get_entity()).map(VarInt));
                    teams.extend(shown.team_removal());
                }
            });
        packets.extend(encode(&CRemoveEntities::new(&entities)));
        packets.extend(teams.iter().filter_map(encode));

        // The client's own entry stays because its player keeps a reference to it.
        let players: Vec<_> = server
            .player_list()
            .iter()
            .map(|player| player.gameprofile.id)
            .chain(raw.players.iter().copied())
            .filter(|id| *id != self.gameprofile.id)
            .collect();
        packets.extend(encode(&CRemovePlayerInfo::new(&players)));

        let shared = server
            .scoreboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let custom = self
            .custom_scoreboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let scoreboard = match custom.as_ref() {
            Some(CustomScoreboard::Java(scoreboard)) => scoreboard,
            _ => &shared,
        };
        packets.extend(
            scoreboard
                .java_removal()
                .iter()
                .map(|packet| packet.to_vec()),
        );
        drop(custom);
        drop(shared);
        packets.extend((self.java_sidebar_removal().iter()).map(|packet| packet.to_vec()));

        for bossbar in self
            .shown_bossbars
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .chain(&raw.bossbars)
        {
            packets.extend(encode(&CBossEvent::new(bossbar, BosseventAction::Remove)));
        }

        for waypoint in self
            .shown_waypoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .chain(&raw.waypoints)
        {
            packets.extend(encode(&CWaypoint::remove(*waypoint)));
        }

        if self.camera_target_id.load().is_some() {
            packets.extend(encode(&CSetCamera::new(own_id.into())));
        }
        if !self.get_post_effects().is_empty() {
            packets.extend(encode(&CPostEffects::new(&[])));
        }
        if self.has_own_dialog_tags() {
            let loaded = loaded_tags::snapshot();
            let tags = loaded.all(RegistryKey::Dialog);
            packets.extend(encode(&CUpdateRegistryTags::new(
                RegistryKey::Dialog,
                &tags,
            )));
        }
        let empty = TextComponent::empty();
        packets.extend(encode(&CTabList::new(&empty, &empty)));
        // The next server only does this for players who have some there
        let none = CUpdateAdvancements::new(true, Vec::new(), Vec::new(), Vec::new(), false);
        packets.extend(encode(&none));
        packets
    }

    /// Removes what the client knows about its own player. After a hot restart it is still true.
    fn clean_up_own_state(&self, packets: &mut Vec<Vec<u8>>) {
        let own_id = VarInt(self.entity_id());
        for effect in self
            .living_entity
            .active_effects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
        {
            let effect = VarInt(i32::from(effect.id));
            packets.extend(encode(&CRemoveMobEffect::new(own_id, effect)));
        }
        let defaults = self
            .living_entity
            .attributes
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .filter_map(|id| attributes_by_id(*id))
            .filter(|attribute| attribute.client_syncable)
            .map(|attribute| java_property(attribute, attribute.default_value, &[]))
            .collect();
        packets.extend(encode(&CUpdateAttributes::new(own_id, defaults)));
        for group in self
            .item_cooldowns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
        {
            packets.extend(encode(&CItemCooldown::new(group.clone(), VarInt(0))));
        }
        packets.extend(encode(&CPlayClearDialog));
    }
}
