use std::io::Write;

use crate::{
    ClientPacket,
    ser::{NetworkWriteExt, WritingError},
};
use puffkin_data::{custom_block, packet::clientbound::play::LEVEL_EVENT, world::WorldEvent};
use puffkin_util::math::position::BlockPos;
use puffkin_util::version::JavaMinecraftVersion;

use puffkin_macros::java_packet;

/// Sent by the server to trigger a specific sound or particle effect at a world location.
///
/// This is used for a wide variety of effects, from breaking blocks and firework
/// explosions to splashing water or record playing.
#[java_packet(LEVEL_EVENT)]
pub struct CWorldEvent {
    /// The ID of the event to trigger (e.g., 1000 for a bow shoot, 2001 for block break).
    /// Refer to the latest protocol registry for the full list of sound/particle IDs.
    pub event: i32,
    /// The world coordinates where the effect should originate.
    pub location: BlockPos,
    /// Additional metadata associated with the event.
    ///
    /// For example, if breaking a block, this contains the block ID.
    /// For firework particles, it may contain the color or type.
    pub data: i32,
    /// If true, the sound will be played at a constant volume regardless of the
    /// player's distance from the `location`.
    pub disable_relative_volume: bool,
}

impl CWorldEvent {
    #[must_use]
    pub const fn new(
        event: i32,
        location: BlockPos,
        data: i32,
        disable_relative_volume: bool,
    ) -> Self {
        Self {
            event,
            location,
            data,
            disable_relative_volume,
        }
    }
}

/// The data of an event for clients, which don't know the blocks that packs add.
pub(super) fn world_event_data(event: i32, data: i32) -> i32 {
    const WITH_BLOCK: [WorldEvent; 3] = [
        WorldEvent::ParticlesAndSoundDestroyBlock,
        WorldEvent::ParticlesDestroyBlock,
        WorldEvent::ParticlesAndSoundBrushBlockComplete,
    ];
    if WITH_BLOCK
        .iter()
        .any(|with_block| *with_block as i32 == event)
    {
        custom_block::raw_seen_on_java(data)
    } else {
        data
    }
}

impl ClientPacket for CWorldEvent {
    fn write_packet_data(
        &self,
        write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        let mut write = write;
        write.write_i32_be(self.event)?;
        write.write_block_pos(&self.location, version)?;
        write.write_i32_be(world_event_data(self.event, self.data))?;
        write.write_bool(self.disable_relative_volume)?;

        Ok(())
    }
}
