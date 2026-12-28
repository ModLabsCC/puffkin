//! Keeps the converted skins, so that a skin is only converted again after it changed.

use std::{io, path::PathBuf};

use puffkin_core::plugin::cache::{calculate_hash_for_bytes, write_atomically};
use puffkin_protocol::{Property, bedrock::client::Skin, serial::PacketWrite};
use serde::{Deserialize, Serialize};
use tokio::{fs::File, io::AsyncReadExt};

use crate::api::textures;

const MAX_BYTES: u64 = 1024 * 1024;

/// The converted skin of a player.
#[derive(Serialize, Deserialize)]
struct Entry {
    /// The [`appearance`] that was converted.
    appearance: String,
    value: Box<str>,
    signature: Box<str>,
}

pub struct SkinCache {
    pub folder: PathBuf,
}

impl SkinCache {
    fn path(&self, xuid: &str) -> PathBuf {
        self.folder.join(format!("{xuid}.json"))
    }

    /// Returns what the player looked like last time and the textures for it.
    pub async fn load(&self, xuid: &str) -> Option<(String, Property)> {
        let file = File::open(self.path(xuid)).await.ok()?;
        let mut json = Vec::new();
        file.take(MAX_BYTES).read_to_end(&mut json).await.ok()?;
        let entry: Entry = serde_json::from_slice(&json).ok()?;
        Some((entry.appearance, textures(&entry.value, &entry.signature)?))
    }

    pub async fn save(
        &self,
        xuid: &str,
        appearance: String,
        textures: &Property,
    ) -> io::Result<()> {
        let entry = Entry {
            appearance,
            value: textures.value.clone(),
            signature: textures.signature.clone().unwrap_or_default(),
        };
        write_atomically(&self.path(xuid), &serde_json::to_vec(&entry)?).await
    }
}

/// Identifies what is converted: a skin without its cape.
pub fn appearance(skin: &Skin) -> Option<String> {
    let mut skin = skin.clone();
    skin.cape_width = 0;
    skin.cape_height = 0;
    skin.cape_data.clear();
    skin.cape_id.clear();
    skin.full_id.clear();
    skin.persona_cape_on_classic = false;
    let mut bytes = Vec::new();
    skin.write(&mut bytes).ok()?;
    Some(calculate_hash_for_bytes(&bytes))
}
