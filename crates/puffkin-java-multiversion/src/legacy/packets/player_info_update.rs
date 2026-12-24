//! Pre-26.3 encodings of `CPlayerInfoUpdate`; `puffkin-protocol` already writes them per version.

use crate::legacy::LegacyWrite;
use puffkin_protocol::ClientPacket;
use puffkin_protocol::java::client::play::CPlayerInfoUpdate;
use puffkin_protocol::ser::WritingError;
use puffkin_util::version::JavaMinecraftVersion;
use std::io::Write;

impl LegacyWrite for CPlayerInfoUpdate<'_> {
    fn write_legacy(
        &self,
        write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        self.write_packet_data(write, version)
    }
}
