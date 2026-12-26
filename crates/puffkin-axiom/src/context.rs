//! One player's packets and what is sent back.

use std::sync::Arc;

use puffkin_config::AxiomConfig;
use puffkin_core::{entity::player::Player, net::DisconnectReason, server::Server, world::World};
use puffkin_protocol::{
    java::client::play::CCustomPayload,
    ser::{NetworkWriteExt, ReadingError, WritingError},
};
use puffkin_util::text::{TextComponent, color::NamedColor};
use tracing::warn;

use crate::{
    Axiom, annotations, blueprints, edit, entities, hotbars, markers, permission::Permission,
    place, player, properties, request, tick_blocks, tunnel, wire::ClientBlocks,
};

const TUNNEL: &str = "axiom:tunnel";
const HELLO: &str = "axiom:hello";
const SET_GAMEMODE: &str = "axiom:set_gamemode";

/// The channels a client may send on, for the greeting of the server.
pub fn channels(config: &AxiomConfig) -> Vec<&'static str> {
    let mut channels = vec![
        TUNNEL,
        HELLO,
        SET_GAMEMODE,
        "axiom:set_fly_speed",
        "axiom:teleport",
        "axiom:set_world_time",
        "axiom:set_no_physical_trigger",
        "axiom:set_world_property",
        "axiom:request_chunk_data",
        "axiom:set_block",
        "axiom:set_buffer",
        "axiom:tick_blocks",
        "axiom:request_entity_data",
        "axiom:spawn_entity",
        "axiom:manipulate_entity",
        "axiom:delete_entity",
        "axiom:marker_nbt_request",
    ];
    if config.blueprint_sharing {
        channels.extend(["axiom:request_blueprint", "axiom:upload_blueprint"]);
    }
    if config.annotations {
        channels.push("axiom:annotation_update");
    }
    channels
}

/// Channels that only clients before protocol 9 send on.
pub const OLDER_CHANNELS: &[&str] = &[
    "axiom:request_block_entity",
    "axiom:set_hotbar_slot",
    "axiom:switch_active_hotbar",
    "axiom:set_editor_views",
];

/// `AxiomPaper.getPacketCollectionReadLimit`.
const MAX_LIST_LENGTH: usize = 1024;
const MAX_LARGE_LIST_LENGTH: usize = 32_767;

/// A player and where they play.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub axiom: &'a Axiom,
    pub server: &'a Arc<Server>,
    pub player: &'a Arc<Player>,
}

impl Context<'_> {
    /// Handles a packet. Clients that send broken ones are kicked, like in the plugin.
    pub fn receive(self, channel: &str, data: &[u8]) {
        let result = match channel {
            HELLO => self.hello(&mut &*data),
            // Without Axiom the client leaves its editor, and then asks for its old game mode.
            SET_GAMEMODE => player::set_gamemode(self, &mut &*data),
            _ if !self.is_active() => return,
            TUNNEL => self.tunnel(data),
            _ => self.dispatch(channel, &mut &*data).map(drop),
        };
        if let Err(error) = result {
            self.kick(format!("Error while processing packet {channel}: {error}"));
        }
    }

    fn tunnel(self, part: &[u8]) -> Result<(), ReadingError> {
        let max_size = self.axiom.config.max_packet_size as usize;
        let packet = self
            .axiom
            .with_session(self.player, |session| session.partial.push(part, max_size))
            .transpose()?
            .flatten();
        let Some(packet) = packet else {
            return Ok(());
        };
        let (channel, data) = tunnel::open_packet(&packet, max_size)?;
        let mut reader = data.as_ref();
        if !self.dispatch(channel, &mut reader)? {
            return Err(ReadingError::Message(format!("unknown packet {channel}")));
        }
        if !reader.is_empty() {
            return Err(ReadingError::Message(format!(
                "failed to fully read {channel}"
            )));
        }
        Ok(())
    }

    /// Returns false for channels nobody listens to. Every handler reads the whole packet before
    /// it checks permissions, because clients are kicked for data that is left over.
    fn dispatch(self, channel: &str, reader: &mut &[u8]) -> Result<bool, ReadingError> {
        if !self.axiom.channels.contains(&channel) && !OLDER_CHANNELS.contains(&channel) {
            return Ok(false);
        }
        match channel {
            SET_GAMEMODE => player::set_gamemode(self, reader)?,
            "axiom:set_fly_speed" => player::set_fly_speed(self, reader)?,
            "axiom:teleport" => player::teleport(self, reader)?,
            "axiom:set_no_physical_trigger" => player::set_no_physical_trigger(self, reader)?,
            "axiom:set_world_time" => properties::set_time(self, reader)?,
            "axiom:set_world_property" => properties::set_property(self, reader)?,
            "axiom:request_chunk_data" => request::request_chunks(self, reader)?,
            "axiom:request_block_entity" => request::request_block_entities(self, reader)?,
            "axiom:set_block" => place::set_blocks(self, reader)?,
            "axiom:set_buffer" => edit::set_buffer(self, reader)?,
            "axiom:tick_blocks" => tick_blocks::tick_blocks(self, reader)?,
            "axiom:request_entity_data" => entities::request_data(self, reader)?,
            "axiom:spawn_entity" => entities::spawn(self, reader)?,
            "axiom:manipulate_entity" => entities::manipulate(self, reader)?,
            "axiom:delete_entity" => entities::delete(self, reader)?,
            "axiom:marker_nbt_request" => markers::request_nbt(self, reader)?,
            "axiom:request_blueprint" => blueprints::request(self, reader)?,
            "axiom:upload_blueprint" => blueprints::upload(self, reader)?,
            "axiom:annotation_update" => annotations::update(self, reader)?,
            "axiom:set_hotbar_slot" => hotbars::set_slot(self, reader)?,
            "axiom:switch_active_hotbar" => hotbars::switch(self, reader)?,
            "axiom:set_editor_views" => hotbars::set_views(self, reader)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn is_active(self) -> bool {
        self.blocks().is_some()
    }

    /// How the client names blocks. `None` if the player doesn't use Axiom.
    pub fn blocks(self) -> Option<ClientBlocks> {
        self.axiom
            .with_session(self.player, |session| session.blocks().cloned())
            .flatten()
    }

    /// How many entries a list may have.
    pub const fn list_limit(self) -> usize {
        if self.axiom.config.allow_large_payloads {
            MAX_LARGE_LIST_LENGTH
        } else {
            MAX_LIST_LENGTH
        }
    }

    pub fn may(self, permission: Permission) -> bool {
        permission.is_granted(self.server, self.player)
    }

    /// Whether the player is in the world of this name and may change it.
    pub fn may_modify(self, world: &World, name: &str) -> bool {
        world.world_key() == name && self.axiom.rules.allows_world(name)
    }

    pub fn send(self, channel: &str, write: impl FnOnce(&mut Vec<u8>) -> Result<(), WritingError>) {
        let mut data = Vec::new();
        match write(&mut data) {
            Ok(()) => self
                .player
                .try_send_client_packet(&CCustomPayload::new(channel, &data)),
            Err(error) => warn!("Failed to write an {channel} packet: {error}"),
        }
    }

    /// Turns Axiom off on the client and gives the reason.
    pub fn goodbye(self, reason: &str) {
        self.send("axiom:goodbye", |data| data.write_string(reason));
    }

    pub fn warn(self, message: String) {
        warn_player(self.player, message);
    }

    pub fn kick(self, message: String) {
        self.player
            .kick(DisconnectReason::Kicked, &TextComponent::text(message));
    }
}

pub fn warn_player(player: &Player, message: String) {
    player.send_system_message(&TextComponent::text(message).color_named(NamedColor::Red));
}
