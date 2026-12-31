//! What clients only learn in the configuration phase.

use std::io;

use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::java::client::config::CUpdateTags;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::JavaClient;
use crate::server::Server;

/// Identifies what a server tells its clients there, to find out whether they need it again on
/// another server.
#[derive(Serialize, Deserialize)]
pub struct Fingerprint {
    /// Clients cannot get other registries while they are in the game.
    pub registries: String,
    pub tags: String,
}

impl Fingerprint {
    pub fn of(server: &Server) -> Self {
        let mut registries = Sha256::new();
        registries.update(CURRENT_MC_VERSION.to_string());
        hash_registries(&mut registries, server);
        let mut tags = Sha256::new();
        hash_tags(&mut tags);
        Self {
            registries: hex::encode(registries.finalize()),
            tags: hex::encode(tags.finalize()),
        }
    }
}

pub fn hash_registries(hash: &mut Sha256, server: &Server) {
    for feature in server.get_enabled_features() {
        hash_bytes(hash, feature.as_bytes());
    }
    // Datapack registries are in another order in every process, which clients do not notice.
    let synced = server.datapack_manager.synced_registries();
    let mut registries: Vec<_> = synced.registries().iter().collect();
    registries.sort_unstable_by(|a, b| a.registry_id.cmp(&b.registry_id));
    for registry in registries {
        hash_bytes(hash, registry.registry_id.as_bytes());
        for entry in &registry.registry_entries {
            hash_bytes(hash, entry.entry_id.as_bytes());
            if let Some(data) = &entry.data {
                hash_nbt_bytes(hash, data);
            }
        }
    }
}

pub fn hash_tags(hash: &mut Sha256) {
    let tags = puffkin_data::loaded_tags::snapshot();
    if let Ok(tags) = JavaClient::encode_packet(&CUpdateTags::new(&tags)) {
        hash.update(tags);
    }
}

fn hash_bytes(hash: &mut Sha256, bytes: &[u8]) {
    hash.update(bytes.len().to_le_bytes());
    hash.update(bytes);
}

/// Hashes unnamed NBT by content: compounds are serialized in another order in every process.
fn hash_nbt_bytes(hash: &mut Sha256, bytes: &[u8]) {
    let mut reader = NbtReadHelperJava::new(NbtStreamReader(io::Cursor::new(bytes)));
    match NbtTag::deserialize(&mut reader) {
        Ok(tag) => hash_nbt(hash, &tag),
        Err(_) => hash_bytes(hash, bytes),
    }
}

fn hash_nbt(hash: &mut Sha256, tag: &NbtTag) {
    hash.update([tag.get_type_id()]);
    match tag {
        NbtTag::Compound(compound) => {
            let mut children: Vec<_> = compound.child_tags.iter().collect();
            children.sort_unstable_by_key(|(name, _)| *name);
            hash.update(children.len().to_le_bytes());
            for (name, child) in children {
                hash_bytes(hash, name.as_bytes());
                hash_nbt(hash, child);
            }
        }
        NbtTag::List(children) => {
            hash.update(children.len().to_le_bytes());
            for child in children {
                hash_nbt(hash, child);
            }
        }
        value => hash_bytes(hash, value.to_string().as_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use puffkin_nbt::{Nbt, compound::NbtCompound};

    use super::*;

    #[test]
    fn registry_entries_are_compared_by_content() {
        fn fingerprint(names: impl Iterator<Item = i32>, last: i32) -> Vec<u8> {
            let mut effects = NbtCompound::new();
            for name in names {
                effects.put_int(&name.to_string(), name);
            }
            effects.put_int("last", last);
            let mut entry = NbtCompound::new();
            entry.put("effects", NbtTag::List(vec![NbtTag::Compound(effects)]));
            let mut hash = Sha256::new();
            hash_nbt_bytes(&mut hash, &Nbt::from(entry).write_unnamed());
            hash.finalize().to_vec()
        }

        assert_eq!(fingerprint(0..32, 1), fingerprint((0..32).rev(), 1));
        assert_ne!(fingerprint(0..32, 1), fingerprint(0..32, 2));
    }
}
