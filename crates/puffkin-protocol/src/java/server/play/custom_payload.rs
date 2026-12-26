use puffkin_data::packet::serverbound::play::CUSTOM_PAYLOAD;
use puffkin_macros::java_packet;
use puffkin_util::version::JavaMinecraftVersion;

use crate::{MAX_PACKET_DATA_SIZE, ReadingError, ServerPacket, ser::NetworkReadSliceExt};

/// A packet used for custom communication between the client and server.
///
/// This allows mods, plugins, or proxy software to send proprietary data over the standard
/// Minecraft protocol.
#[java_packet(CUSTOM_PAYLOAD)]
pub struct SCustomPayload<'a> {
    /// The name of the channel used to distinguish different types of messages.
    /// Example: `minecraft:brand` or `voicechat:request_secret`.
    pub channel: &'a str,
    /// The payload sent by the client. Can be longer than [`Self::MAX_PAYLOAD_SIZE`].
    pub data: &'a [u8],
}

impl SCustomPayload<'_> {
    /// Vanilla's limit. Some mods have a higher one of their own, so whoever knows the channels
    /// checks it.
    pub const MAX_PAYLOAD_SIZE: usize = 32_767;
}

impl<'a> ServerPacket<'a> for SCustomPayload<'a> {
    fn read(read: &mut &'a [u8], _version: &JavaMinecraftVersion) -> Result<Self, ReadingError> {
        Ok(Self {
            channel: read.get_str_borrowed()?,
            data: read.read_remaining_slice_borrowed(MAX_PACKET_DATA_SIZE)?,
        })
    }
}

impl crate::ClientPacket for SCustomPayload<'_> {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        _version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        use crate::ser::NetworkWriteExt;
        write.write_string(self.channel)?;
        write.write_slice(self.data)?;
        Ok(())
    }
}
