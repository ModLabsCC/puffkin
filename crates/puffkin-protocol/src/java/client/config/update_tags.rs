use std::io::Write;

use crate::{
    ClientPacket, WritingError, java::client::play::write_registry_tags, ser::NetworkWriteExt,
};

use puffkin_data::{loaded_tags::Snapshot, packet::clientbound::config::UPDATE_TAGS};
use puffkin_macros::java_packet;
use puffkin_util::version::JavaMinecraftVersion;

#[java_packet(UPDATE_TAGS)]
pub struct CUpdateTags<'a> {
    pub tags: &'a Snapshot,
}

impl<'a> CUpdateTags<'a> {
    #[must_use]
    pub const fn new(tags: &'a Snapshot) -> Self {
        Self { tags }
    }
}

impl ClientPacket for CUpdateTags<'_> {
    fn write_packet_data(
        &self,
        mut write: impl Write,
        version: &JavaMinecraftVersion,
    ) -> Result<(), WritingError> {
        write.write_list(
            &self.tags.network_tags(*version),
            |p, (registry_key, values)| write_registry_tags(p, *registry_key, values),
        )
    }
}
