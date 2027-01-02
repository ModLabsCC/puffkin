use puffkin_data::packet::clientbound::play::STORE_COOKIE;
use puffkin_macros::java_packet;

use crate::ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt, ReadingError};
use crate::{ClientPacket, ServerPacket};
use puffkin_util::version::JavaMinecraftVersion;

/// Stores some arbitrary data on the client, which persists between server transfers.
/// The Notchian client only accepts cookies of up to 5 kiB in size.
#[java_packet(STORE_COOKIE)]
pub struct CStoreCookie<'a> {
    pub key: &'a str,
    pub payload: &'a [u8], // 5120,
}

impl<'a> CStoreCookie<'a> {
    /// Vanilla `ClientboundStoreCookiePacket.MAX_PAYLOAD_SIZE`.
    pub const MAX_PAYLOAD_SIZE: usize = 5120;

    #[must_use]
    pub const fn new(key: &'a str, payload: &'a [u8]) -> Self {
        Self { key, payload }
    }
}

impl ClientPacket for CStoreCookie<'_> {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        _version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        write.write_string(self.key)?;
        write.write_var_int(&crate::VarInt(self.payload.len() as i32))?;
        write
            .write_all(self.payload)
            .map_err(|_| crate::ser::WritingError::Message("IO Error".into()))?;
        Ok(())
    }
}

impl<'a> ServerPacket<'a> for CStoreCookie<'a> {
    fn read(read: &mut &'a [u8], _version: &JavaMinecraftVersion) -> Result<Self, ReadingError> {
        let key = read.get_str_borrowed()?;
        let length = read.get_var_int()?.0 as usize;
        if length > Self::MAX_PAYLOAD_SIZE {
            return Err(ReadingError::TooLarge("CStoreCookie".to_string()));
        }
        Ok(Self::new(key, read.read_slice_borrowed(length)?))
    }
}
