//! Pre-26.3 encodings from `puffkin-protocol`'s `java/client/config/add_resource_pack.rs`.

use crate::legacy::{LegacyWrite, LegacyWriteExt};
use puffkin_protocol::java::client::config::CConfigAddResourcePack;
use puffkin_protocol::ser::NetworkWriteExt;
use puffkin_util::version::JavaMinecraftVersion;

impl LegacyWrite for CConfigAddResourcePack<'_> {
    fn write_legacy(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), puffkin_protocol::ser::WritingError> {
        if *version >= JavaMinecraftVersion::V_1_20_3 {
            write.write_uuid(self.uuid)?;
        }
        write.write_string(self.url)?;
        write.write_string(self.hash)?;
        if *version >= JavaMinecraftVersion::V_1_17 {
            write.write_bool(self.forced)?;
            write.write_bool(self.prompt_message.is_some())?;
            if let Some(prompt) = &self.prompt_message {
                write.write_component_legacy(prompt, version)?;
            }
        }
        Ok(())
    }
}
