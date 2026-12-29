use crate::ser::{NetworkReadExt, NetworkReadSliceExt, NetworkWriteExt};
use crate::{ClientPacket, ServerPacket, VarInt};
use puffkin_data::packet::clientbound::play::TRANSFER;
use puffkin_macros::java_packet;
use puffkin_util::version::JavaMinecraftVersion;

#[java_packet(TRANSFER)]
pub struct CTransfer<'a> {
    pub host: &'a str,
    pub port: VarInt,
}

impl<'a> CTransfer<'a> {
    #[must_use]
    pub const fn new(host: &'a str, port: VarInt) -> Self {
        Self { host, port }
    }
}

impl ClientPacket for CTransfer<'_> {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        write.write_string(self.host)?;
        write.write_var_int(&self.port)?;
        if *version >= JavaMinecraftVersion::V_26_4 {
            write.write_var_int(&VarInt(0))?;
        }
        Ok(())
    }
}

impl<'a> ServerPacket<'a> for CTransfer<'a> {
    fn read(
        read: &mut &'a [u8],
        version: &JavaMinecraftVersion,
    ) -> Result<Self, crate::ReadingError> {
        let host = read.get_str_borrowed()?;
        let port = read.get_var_int()?;
        if *version >= JavaMinecraftVersion::V_26_4 {
            read.get_var_int()?;
        }
        Ok(Self { host, port })
    }
}
