// Last verified for v2169

use puffkin_macros::packet;

use crate::{
    codec::var_uint::VarUInt,
    serial::{PacketRead, PacketWrite},
};

/// Synchronizes world difficulty level to the client.
#[derive(PacketRead, PacketWrite)]
#[packet(60)]
pub struct CSetDifficulty {
    /// World difficulty value (0: Peaceful, 1: Easy, 2: Normal, 3: Hard).
    pub difficulty: VarUInt,
}
