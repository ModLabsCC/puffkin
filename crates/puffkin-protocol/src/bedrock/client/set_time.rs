// Last verified for v2169

use puffkin_macros::packet;

use crate::{
    codec::var_int::VarInt,
    serial::{PacketRead, PacketWrite},
};

/// Sent by the server to synchronize the day-night cycle time (in ticks) with the client.
#[derive(PacketRead, PacketWrite)]
#[packet(10)]
pub struct CSetTime {
    /// In-game time of day in ticks.
    pub time: VarInt,
}

impl CSetTime {
    #[must_use]
    pub const fn new(time: i32) -> Self {
        Self { time: VarInt(time) }
    }
}
