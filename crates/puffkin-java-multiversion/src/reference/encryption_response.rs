//! Pre-26.3 encodings from `puffkin-protocol`'s `java/server/login/encryption_response.rs`.

use super::ReferenceWrite;
use puffkin_protocol::ClientPacket;
use puffkin_protocol::java::server::login::SEncryptionResponse;
use puffkin_util::version::JavaMinecraftVersion;

impl ReferenceWrite for SEncryptionResponse {
    fn write_legacy(
        &self,
        mut write: impl std::io::Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), puffkin_protocol::ser::WritingError> {
        use puffkin_protocol::ser::NetworkWriteExt;
        let Self::Rsa {
            shared_secret,
            verify_token,
        } = self
        else {
            return self.write_packet_data(write, version);
        };
        if *version <= JavaMinecraftVersion::V_1_7_6 {
            write.write_i16_be(shared_secret.len() as i16)?;
            write.write_all(shared_secret)?;
            write.write_i16_be(verify_token.len() as i16)?;
            write.write_all(verify_token)?;
            return Ok(());
        }
        write.write_var_int(&puffkin_protocol::VarInt(shared_secret.len() as i32))?;
        write.write_all(shared_secret)?;
        if version >= &JavaMinecraftVersion::V_1_19 && version < &JavaMinecraftVersion::V_1_19_3 {
            write.write_bool(true)?;
        }
        write.write_var_int(&puffkin_protocol::VarInt(verify_token.len() as i32))?;
        write.write_all(verify_token)?;
        Ok(())
    }
}
