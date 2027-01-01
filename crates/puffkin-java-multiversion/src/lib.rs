//! Translates between the current Java protocol and the ones of older clients, so that the server
//! only ever speaks the current version.
//!
//! Ported from <https://github.com/Pumpkin-MC/pumpkin-java-multiversion>. The older versions' data
//! comes from `assets/java_multiversion`, see its `NOTICE.md`.

// Packets take the version by reference in `puffkin-protocol` too. The outer `Option` of nested
// ones is a payload that ended early.
#![allow(clippy::trivially_copy_pass_by_ref, clippy::option_option)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod block_states;
mod legacy;
mod packet;
#[cfg(test)]
mod reference;
mod remap;
mod translate;

pub use block_states::ClientBlockStates;
pub use legacy::ids::{clientbound_to_current, serverbound_id};
pub use packet::translator::{
    ChunkTranslator, PlayTranslator, connection_packet_from_current, connection_packet_to_current,
    play_packet_answer, play_packet_to_current,
};
pub use translate::{
    block::section_updates, entity_data::skip_entity_value, inventory::read_item_for_version,
    item::write_item_for_version, nbt::split_network_nbt, player_info::listed_players,
    recipe::skip_slot_display, trade::skip_item_cost,
};

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_util::version::JavaMinecraftVersion;

/// Whether clients on this older version can join.
#[must_use]
pub fn supports(version: JavaMinecraftVersion) -> bool {
    version != CURRENT_MC_VERSION && legacy::KNOWN_VERSIONS.contains(&version)
}
