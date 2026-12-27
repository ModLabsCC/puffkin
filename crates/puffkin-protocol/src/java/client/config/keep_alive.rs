use puffkin_data::packet::clientbound::config::KEEP_ALIVE;
use puffkin_macros::java_packet;

use crate::ClientPacket;
use crate::ser::NetworkWriteExt;
use puffkin_util::version::JavaMinecraftVersion;

/// Asks the client for a sign of life, which it answers with the same ID.
#[java_packet(KEEP_ALIVE)]
pub struct CConfigKeepAlive {
    pub keep_alive_id: i64,
}

impl CConfigKeepAlive {
    #[must_use]
    pub const fn new(keep_alive_id: i64) -> Self {
        Self { keep_alive_id }
    }
}

impl ClientPacket for CConfigKeepAlive {
    fn write_packet_data(
        &self,
        mut write: impl std::io::Write,
        _version: &JavaMinecraftVersion,
    ) -> Result<(), crate::ser::WritingError> {
        write.write_i64_be(self.keep_alive_id)?;
        Ok(())
    }
}
