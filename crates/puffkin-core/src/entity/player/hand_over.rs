use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_protocol::RawPacket;
use puffkin_protocol::java::client::play::{
    CPlayerInfoUpdate, CSetChunkCacheRadius, CSetEntityMetadata, CSetSimulationDistance,
    Player as PlayerInfo, PlayerAction, PlayerInfoFlags,
};
use puffkin_protocol::java::server::play::SPlayerInput;
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};

use super::Player;
use crate::entity::EntityBase;
use crate::entity::attributes::send_attribute_updates_for_living;
use crate::entity::living::attributes_by_id;
use crate::net::java::{JavaClient, hand_over::PlaySession};
use crate::server::Server;

impl Player {
    /// Takes over what the client knows from the previous process. Replaces the login packet of a
    /// new player, after which the client would rebuild its world.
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

        self.teleport_id_count
            .store(session.last_teleport_id, Ordering::Relaxed);
        *self
            .awaiting_teleport
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = session
            .awaiting_teleport
            .map(|(id, [x, y, z])| (id.into(), Vector3::new(x, y, z)));

        self.last_input.store(session.input, Ordering::Relaxed);
        self.get_entity()
            .set_sneaking(session.input & SPlayerInput::SNEAK != 0);
        self.living_entity.set_sprinting(session.sprinting);
        self.set_client_loaded(true);
    }

    /// Replaces the client's own metadata and attributes, which may hold values from the previous
    /// process, then hands over the packets that process received but did not handle.
    pub(crate) fn finish_resuming(
        &self,
        client: &JavaClient,
        server: &Server,
        session: PlaySession,
    ) {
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

        for (id, payload) in session.inbound {
            self.inbound_packets.push(RawPacket {
                id,
                payload: payload.into(),
            });
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::PoisonError;
    use std::sync::atomic::Ordering;

    use puffkin_inventory::screen_handler::ScreenHandler;
    use puffkin_protocol::ClientPacket;
    use puffkin_protocol::java::client::play::{
        BosseventAction, CBossEvent, CPostEffects, CRemoveEntities, CRemovePlayerInfo, CSetCamera,
        CTabList,
    };
    use puffkin_util::text::TextComponent;

    use super::super::{ChatSession, CustomScoreboard, MessageCache, Player};
    use crate::entity::EntityBase;
    use crate::net::java::{JavaClient, hand_over::PlaySession};
    use crate::server::Server;

    fn encode<P: ClientPacket>(packet: &P) -> Option<Vec<u8>> {
        JavaClient::encode_packet(packet)
            .ok()
            .map(|packet| packet.to_vec())
    }

    impl Player {
        /// Ends what cannot continue in the next process, then describes what the client shows.
        /// `None` if the player has to join again there, with a loading screen.
        pub(crate) fn leave_for_hot_restart(&self, server: &Server) -> Option<PlaySession> {
            let client = self.client.java()?;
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

            let world = self.world();
            if self.living_entity.is_dead_or_dying()
                || !self.has_client_loaded()
                || self.is_changing_dimension.load(Ordering::Relaxed)
                || client.sent_raw_packets.load(Ordering::Relaxed)
                || world.get_player_by_uuid(self.gameprofile.id).is_none()
            {
                return None;
            }

            let chunks = self
                .chunk_sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .sent_chunks()
                .map(|chunk| (chunk.x, chunk.y))
                .collect();
            let awaiting_teleport = self
                .awaiting_teleport
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map(|(id, position)| (id.0, [position.x, position.y, position.z]));
            Some(PlaySession {
                entity_id: self.entity_id(),
                cleanup: self.client_cleanup(server),
                chunks,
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

        fn client_cleanup(&self, server: &Server) -> Vec<Vec<u8>> {
            let mut packets = Vec::new();

            let own_id = self.entity_id();
            let mut entities = Vec::new();
            self.world()
                .entity_tracker
                .for_each_entity_tracked_by(self, |entity| {
                    let id = entity.get_entity().entity_id;
                    if id != own_id {
                        entities.push(id.into());
                    }
                });
            packets.extend(encode(&CRemoveEntities::new(&entities)));

            // The client's own entry stays because its player keeps a reference to it.
            let players: Vec<_> = server
                .player_list()
                .iter()
                .map(|player| player.gameprofile.id)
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
            {
                packets.extend(encode(&CBossEvent::new(bossbar, BosseventAction::Remove)));
            }

            if self.camera_target_id.load().is_some() {
                packets.extend(encode(&CSetCamera::new(own_id.into())));
            }
            if !self.get_post_effects().is_empty() {
                packets.extend(encode(&CPostEffects::new(&[])));
            }
            let empty = TextComponent::empty();
            packets.extend(encode(&CTabList::new(&empty, &empty)));
            packets
        }
    }
}
