// Last verified for v2169

use crate::{
    codec::var_int::VarInt,
    serial::{PacketRead, PacketWrite},
};
use puffkin_macros::packet;

/// Updates player health (legacy packet; attribute updates are typically preferred).
#[derive(PacketRead, PacketWrite)]
#[packet(42)]
pub struct CSetHealth {
    /// New health value assigned to the player.
    pub health: VarInt,
}
