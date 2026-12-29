//! The resource pack that every Bedrock player gets. It has the actor that shows displays.

use std::{
    io::{self, Cursor, Write},
    sync::LazyLock,
};

use bytes::Bytes;
use puffkin_nbt::{Nbt, NbtCompound, deserializer::NbtReadHelperBedrock, tag::NbtTag};
use puffkin_protocol::bedrock::client::CAvailableActorIdentifiers;
use serde_json::json;
use sha2::{Digest, Sha256};
use tracing::error;
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::entity::decoration::display::DisplayEntity;

macro_rules! pack_files {
    ($($path:literal),* $(,)?) => {
        [$((
            $path,
            include_bytes!(concat!("../../../../../assets/bedrock/puffkin_pack/", $path)),
        )),*]
    };
}

static FILES: [(&str, &[u8]); 3] = pack_files![
    "animations/display.animation.json",
    "entity/display.entity.json",
    "models/entity/display.geo.json",
];

pub struct BuiltInPack {
    pub id: Uuid,
    pub data: Bytes,
}

impl BuiltInPack {
    pub const VERSION: &str = "1.0.0";

    fn build() -> io::Result<Self> {
        let mut hash = Sha256::new();
        for (path, data) in FILES {
            hash.update(path);
            hash.update(data);
        }
        // Clients keep packs by their id, so other content needs another one
        let id = Uuid::new_v3(&Uuid::NAMESPACE_OID, &hash.finalize());
        let manifest = json!({
            "format_version": 2,
            "header": {
                "name": "Puffkin",
                "description": "Shows what Minecraft Bedrock doesn't know",
                "uuid": id,
                "version": [1, 0, 0],
                "min_engine_version": [1, 26, 0],
            },
            "modules": [{
                "type": "resources",
                "uuid": Uuid::new_v3(&id, b"resources"),
                "version": [1, 0, 0],
            }],
        });

        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut add = |path: &str, data: &[u8]| {
            zip.start_file(path, SimpleFileOptions::default())?;
            zip.write_all(data)
        };
        add("manifest.json", manifest.to_string().as_bytes())?;
        for (path, data) in FILES {
            add(path, data)?;
        }
        Ok(Self {
            id,
            data: zip.finish()?.into_inner().into(),
        })
    }
}

/// The actors of the game and that of the pack. Clients refuse to show any other.
pub fn actor_identifiers() -> Option<&'static CAvailableActorIdentifiers> {
    /// Above those of the game.
    const DISPLAY_RUNTIME_ID: i32 = 100_000;

    static ACTORS: LazyLock<Option<CAvailableActorIdentifiers>> = LazyLock::new(|| {
        let data = include_bytes!("../../../../../assets/bedrock/entity_identifiers.nbt");
        let mut identifiers = Nbt::read(&mut NbtReadHelperBedrock::new(Cursor::new(&data[..])))
            .inspect_err(|err| error!("Failed to read the Bedrock actors: {err}"))
            .ok()?;
        let mut display = NbtCompound::new();
        display.put_string("bid", String::new());
        display.put_bool("hasspawnegg", false);
        display.put_string("id", DisplayEntity::BEDROCK_IDENTIFIER.into());
        display.put_int("rid", DISPLAY_RUNTIME_ID);
        display.put_bool("summonable", false);
        let mut actors = identifiers.root_tag.get_list("idlist")?.to_vec();
        actors.push(NbtTag::Compound(display));
        identifiers.root_tag.put_list("idlist", actors);
        Some(CAvailableActorIdentifiers { identifiers })
    });
    ACTORS.as_ref()
}

/// The pack, unless it couldn't be built.
pub fn built_in_pack() -> Option<&'static BuiltInPack> {
    static PACK: LazyLock<Option<BuiltInPack>> = LazyLock::new(|| {
        BuiltInPack::build()
            .inspect_err(|err| error!("Failed to build the Bedrock resource pack: {err}"))
            .ok()
    });
    PACK.as_ref()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn the_pack_has_its_files() {
        let pack = built_in_pack().unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&pack.data[..])).unwrap();
        let mut read = |path: &str| {
            let mut json = String::new();
            let mut file = zip.by_name(path).unwrap();
            file.read_to_string(&mut json).unwrap();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        let manifest = read("manifest.json");
        assert_eq!(manifest["header"]["uuid"], pack.id.to_string());
        assert_ne!(manifest["modules"][0]["uuid"], manifest["header"]["uuid"]);
        let entity = read("entity/display.entity.json");
        assert_eq!(
            entity["minecraft:client_entity"]["description"]["identifier"],
            DisplayEntity::BEDROCK_IDENTIFIER
        );
    }

    #[test]
    fn clients_learn_of_the_display_next_to_their_own_actors() {
        let actors = &actor_identifiers().unwrap().identifiers.root_tag;
        let actors = actors.get_list("idlist").unwrap();
        let ids: Vec<_> = actors
            .iter()
            .map(|actor| {
                let actor = actor.extract_compound().unwrap();
                (
                    actor.get_string("id").unwrap(),
                    actor.get_int("rid").unwrap(),
                )
            })
            .collect();
        assert!(ids.iter().any(|(id, _)| *id == "minecraft:armor_stand"));
        let (display, others) = ids.split_last().unwrap();
        assert_eq!(display.0, DisplayEntity::BEDROCK_IDENTIFIER);
        assert!(others.iter().all(|(_, rid)| *rid < display.1));
    }
}
