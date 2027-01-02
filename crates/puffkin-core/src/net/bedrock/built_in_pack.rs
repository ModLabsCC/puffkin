//! The resource pack that every Bedrock player gets. It has the actor that shows displays, the
//! pictures of custom items and blocks, and the models of added mobs.

use std::{
    collections::BTreeMap,
    io::{self, Cursor, Write},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

use bytes::Bytes;
use puffkin_data::{Block, custom_block, custom_item, custom_mob, entity::EntityType, item::Item};
use puffkin_nbt::{Nbt, NbtCompound, deserializer::NbtReadHelperBedrock, tag::NbtTag};
use puffkin_protocol::bedrock::client::{BlockProperty, CAvailableActorIdentifiers};
use serde_json::json;
use sha2::{Digest, Sha256};
use tracing::error;
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::{
    custom_blocks::{self, KnownBlocks},
    custom_items::icon,
    custom_mobs,
};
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
    /// The custom items when it was built.
    pub items: Vec<&'static Item>,
    /// The added blocks when it was built.
    pub blocks: Vec<&'static Block>,
    pub known_blocks: KnownBlocks,
    /// What clients have to know about them, but for their names.
    pub block_definitions: Vec<BlockProperty>,
    /// The added mobs when it was built.
    pub mobs: Vec<&'static EntityType>,
}

impl BuiltInPack {
    pub const VERSION: &str = "1.0.0";

    fn build(
        items: Vec<&'static Item>,
        blocks: Vec<&'static Block>,
        mobs: Vec<&'static EntityType>,
    ) -> io::Result<Self> {
        let pictures: BTreeMap<_, _> = items
            .iter()
            .filter_map(|item| Some((icon(item.registry_key), item.custom?.picture.as_deref()?)))
            .collect();
        let path = |icon: &str| format!("textures/items/{icon}");
        let textures: serde_json::Map<_, _> = pictures
            .keys()
            .map(|icon| (icon.clone(), json!({ "textures": path(icon) })))
            .collect();
        let textures = json!({
            "resource_pack_name": "puffkin",
            "texture_name": "atlas.items",
            "texture_data": textures,
        });
        let textures = textures.to_string();
        let pictures = pictures
            .iter()
            .map(|(icon, picture)| (path(icon) + ".png", *picture));
        let of_blocks = custom_blocks::pack_files(&blocks);
        let of_blocks = of_blocks
            .iter()
            .map(|(path, data)| (path.clone(), data.as_slice()));
        let files: Vec<_> = FILES
            .iter()
            .map(|(path, data)| ((*path).to_owned(), *data))
            .chain([("textures/item_texture.json".into(), textures.as_bytes())])
            .chain(pictures)
            .chain(of_blocks)
            .chain(custom_mobs::pack_files(&mobs))
            .collect();

        let mut hash = Sha256::new();
        for (path, data) in &files {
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
        for (path, data) in files {
            add(&path, data)?;
        }
        Ok(Self {
            id,
            data: zip.finish()?.into_inner().into(),
            items,
            known_blocks: KnownBlocks::new(&blocks),
            block_definitions: custom_blocks::definitions(&blocks),
            blocks,
            mobs,
        })
    }
}

/// The actors of the game, that of displays, and the mobs with a look of their own. Clients refuse
/// to show any other.
pub fn actor_identifiers(mobs: &[&'static EntityType]) -> Option<CAvailableActorIdentifiers> {
    /// Above those of the game.
    const FIRST_RUNTIME_ID: i32 = 100_000;

    static OF_THE_GAME: LazyLock<Option<Nbt>> = LazyLock::new(|| {
        let data = include_bytes!("../../../../../assets/bedrock/entity_identifiers.nbt");
        Nbt::read(&mut NbtReadHelperBedrock::new(Cursor::new(&data[..])))
            .inspect_err(|err| error!("Failed to read the Bedrock actors: {err}"))
            .ok()
    });
    let mut identifiers = OF_THE_GAME.clone()?;
    let mut actors = identifiers.root_tag.get_list("idlist")?.to_vec();
    let mobs = mobs.iter().filter(|mob| mob.bedrock_look().is_some());
    let own = std::iter::once(DisplayEntity::BEDROCK_IDENTIFIER).chain(mobs.map(|mob| mob.name()));
    actors.extend((FIRST_RUNTIME_ID..).zip(own).map(|(runtime_id, name)| {
        let mut actor = NbtCompound::new();
        actor.put_string("bid", String::new());
        actor.put_bool("hasspawnegg", false);
        actor.put_string("id", name.into());
        actor.put_int("rid", runtime_id);
        actor.put_bool("summonable", false);
        NbtTag::Compound(actor)
    }));
    identifiers.root_tag.put_list("idlist", actors);
    Some(CAvailableActorIdentifiers { identifiers })
}

/// The pack for a client that joins now, unless it couldn't be built.
pub fn built_in_pack() -> Option<Arc<BuiltInPack>> {
    static PACK: Mutex<Option<Arc<BuiltInPack>>> = Mutex::new(None);

    let (items, blocks, mobs) = (custom_item::all(), custom_block::all(), custom_mob::all());
    let counts = [items.len(), blocks.len(), mobs.len()];
    let mut pack = PACK.lock().unwrap_or_else(PoisonError::into_inner);
    // They are only ever added
    if pack
        .as_ref()
        .is_none_or(|pack| [pack.items.len(), pack.blocks.len(), pack.mobs.len()] != counts)
    {
        *pack = BuiltInPack::build(items, blocks, mobs)
            .inspect_err(|err| error!("Failed to build the Bedrock resource pack: {err}"))
            .ok()
            .map(Arc::new);
    }
    pack.clone()
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use puffkin_data::custom_mob::BedrockLook;

    use super::*;

    #[test]
    fn the_pack_has_its_files() {
        let picture = b"a picture";
        let base = &Item::EMERALD;
        custom_item::add(
            "pack_test:gems/ruby",
            base,
            Vec::new(),
            Some((*picture).into()),
        )
        .unwrap();
        let pack = built_in_pack().unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&pack.data[..])).unwrap();
        let mut read_file = |path: &str| {
            let mut data = Vec::new();
            let mut file = zip.by_name(path).unwrap();
            file.read_to_end(&mut data).unwrap();
            data
        };
        let mut read =
            |path: &str| serde_json::from_slice::<serde_json::Value>(&read_file(path)).unwrap();
        let manifest = read("manifest.json");
        assert_eq!(manifest["header"]["uuid"], pack.id.to_string());
        assert_ne!(manifest["modules"][0]["uuid"], manifest["header"]["uuid"]);
        let entity = read("entity/display.entity.json");
        assert_eq!(
            entity["minecraft:client_entity"]["description"]["identifier"],
            DisplayEntity::BEDROCK_IDENTIFIER
        );
        let textures = read("textures/item_texture.json");
        let path = &textures["texture_data"]["pack_test.gems_ruby"]["textures"];
        let path = format!("{}.png", path.as_str().unwrap());
        assert_eq!(read_file(&path), picture);
    }

    #[test]
    fn other_items_blocks_and_mobs_make_another_pack() {
        let first = built_in_pack().unwrap();
        custom_item::add("pack_test:other", &Item::EMERALD, Vec::new(), None).unwrap();
        let second = built_in_pack().unwrap();
        assert!(second.items.len() > first.items.len());
        let definition = custom_block::Definition::of(&Block::STONE);
        let block = custom_block::add("pack_test:block", &Item::PAPER, definition).unwrap();
        assert!(built_in_pack().unwrap().blocks.contains(&block));
        let definition = custom_mob::Definition::of(&EntityType::COW);
        let mob = custom_mob::add("pack_test:mob", definition).unwrap();
        let mobs = &built_in_pack().unwrap().mobs;
        assert!(mobs.iter().any(|other| other.is_exactly(mob)));
    }

    #[test]
    fn clients_learn_of_displays_and_mobs_next_to_their_own_actors() {
        let with_look = |name, files| {
            let definition = custom_mob::Definition {
                bedrock_look: Some(BedrockLook { files }),
                ..custom_mob::Definition::of(&EntityType::COW)
            };
            custom_mob::add(name, definition).unwrap()
        };
        let file = ("entity/golem.entity.json".into(), b"{}"[..].into());
        let golem = with_look("actor_test:golem", [file].into());
        let other = with_look("actor_test:other", BTreeMap::new());
        let definition = custom_mob::Definition::of(&EntityType::COW);
        let plain = custom_mob::add("actor_test:plain", definition).unwrap();

        let mobs = [golem, plain, other];
        let actors = actor_identifiers(&mobs).unwrap();
        let actors = actors.identifiers.root_tag.get_list("idlist").unwrap();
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
        let (others, own) = ids.split_at(ids.len() - 3);
        let names: Vec<_> = own.iter().map(|(id, _)| *id).collect();
        let display = DisplayEntity::BEDROCK_IDENTIFIER;
        assert_eq!(names, [display, "actor_test:golem", "actor_test:other"]);
        assert!(own.is_sorted_by(|one, other| one.1 < other.1));
        assert!(others.iter().all(|(_, rid)| *rid < own[0].1));
        let files: Vec<_> = custom_mobs::pack_files(&mobs).collect();
        assert_eq!(files, [("entity/golem.entity.json".into(), &b"{}"[..])]);
    }
}
