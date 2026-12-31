//! The `dimension`s of data packs, which are the worlds to open.

use std::collections::HashMap;

use puffkin_data::dimension::Dimension;
use puffkin_data::material_rule::MaterialRule;
use puffkin_data::noise_router::BaseNoiseRouters;
use puffkin_data::noise_settings::NoiseSettings;
use puffkin_world::biome::ActiveBiomeSupplier;
use puffkin_world::world_info::{
    Dimension as Definition, Dimensions, Generator, GeneratorSettings, WorldInfoError,
};
use serde_json::Value;
use tracing::error;

const FLAT: &str = "minecraft:flat";
const NOISE: &str = "minecraft:noise";

/// Changes the dimensions in `saved` to what data packs say about them, and adds those that only
/// data packs have. `vanilla` are the vanilla ones that the server opens.
pub fn resolve(
    saved: Dimensions,
    mut definitions: HashMap<String, Value>,
    vanilla: &[Dimension],
) -> Result<Dimensions, WorldInfoError> {
    let (mut dimensions, custom): (Dimensions, Dimensions) = saved
        .into_iter()
        .partition(|(name, _)| Dimension::built_in(name).is_some());
    for dimension in vanilla {
        let name = dimension.minecraft_name;
        if let Some(definition) = definitions.remove(name) {
            let definition =
                resolve_vanilla(dimensions.get(name), definition).map_err(|error| {
                    WorldInfoError::DeserializationError(format!(
                        "Datapack dimension '{name}': {error}"
                    ))
                })?;
            dimensions.insert(name.to_owned(), definition);
        }
    }
    let custom = custom.into_iter().map(|(name, saved)| (name, Ok(saved)));
    let packs = definitions
        .into_iter()
        .map(|(name, definition)| (name, serde_json::from_value(definition)));
    // Those of data packs come last to replace the saved ones.
    for (name, definition) in custom.chain(packs) {
        if Dimension::built_in(&name).is_some() {
            continue;
        }
        let definition =
            definition
                .map_err(|error| error.to_string())
                .and_then(|definition: Definition| {
                    check_generator(&definition.generator).map(|()| definition)
                });
        match definition {
            Ok(definition) => {
                dimensions.insert(name, definition);
            }
            Err(reason) => {
                dimensions.remove(&name);
                error!("Can't open the dimension {name}: {reason}");
            }
        }
    }
    Ok(dimensions)
}

/// The world of a vanilla dimension keeps its generator, unless the data pack makes it flat.
fn resolve_vanilla(saved: Option<&Definition>, definition: Value) -> Result<Definition, String> {
    let mut definition: Definition =
        serde_json::from_value(definition).map_err(|error| error.to_string())?;
    if definition.generator.generator_type == FLAT {
        check_generator(&definition.generator)?;
    } else if let Some(saved) = saved {
        definition.generator.clone_from(&saved.generator);
    }
    Ok(definition)
}

/// Whether this server can generate the world.
fn check_generator(generator: &Generator) -> Result<(), String> {
    match generator.generator_type.as_str() {
        FLAT => {
            let settings = generator.settings.as_ref();
            settings
                .and_then(GeneratorSettings::as_flat_settings)
                .map(|_| ())
                .ok_or_else(|| "expected valid minecraft:flat settings".to_owned())
        }
        // TODO: noise settings of data packs, and the vanilla ones without a noise router
        NOISE => {
            let Some(GeneratorSettings::Reference(settings)) = &generator.settings else {
                return Err("noise settings have to be the name of vanilla ones".to_owned());
            };
            if NoiseSettings::from_name(settings).is_none()
                || BaseNoiseRouters::from_name(settings).is_none()
                || MaterialRule::from_name(settings).is_none()
            {
                return Err(format!("the noise settings {settings} are not supported"));
            }
            let biomes = generator.biome_source.as_ref();
            ActiveBiomeSupplier::check(biomes.ok_or("it has no biome_source")?)
        }
        other => Err(format!("the generator {other} is not supported")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::dimension_type;
    use super::*;
    use crate::test_support;
    use crate::world::World;
    use puffkin_data::Block;
    use puffkin_nbt::Nbt;
    use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
    use puffkin_util::math::{position::BlockPos, vector2::Vector2};
    use puffkin_util::world_seed::Seed;
    use puffkin_world::world::BlockFlags;
    use puffkin_world::world_info::WorldGenSettings;
    use serde_json::json;
    use std::path::Path;
    use std::sync::Arc;

    #[test]
    fn noise_datapack_override_preserves_saved_overworld_generator() {
        let saved = WorldGenSettings::new(Seed(0)).dimensions;
        let overworld = Dimension::OVERWORLD;
        let id = overworld.minecraft_name;
        let amplified = WorldGenSettings::from_preset_name("minecraft:amplified", Seed(0))
            .expect("amplified preset");
        let override_definition =
            serde_json::to_value(&amplified.dimensions[id]).expect("serialize noise definition");
        let resolved = resolve(
            saved.clone(),
            HashMap::from([(id.to_owned(), override_definition)]),
            &[overworld],
        )
        .expect("ignore unsupported noise override");

        assert_eq!(resolved, saved);
    }

    #[test]
    fn data_packs_add_dimensions_that_can_be_generated() {
        let saved = WorldGenSettings::new(Seed(0)).dimensions;
        let noise = |settings: &str, biome_source: Value| {
            json!({
                "type": "test:tall",
                "generator": {
                    "type": "minecraft:noise", "settings": settings, "biome_source": biome_source
                }
            })
        };
        let plains = json!({ "type": "minecraft:fixed", "biome": "minecraft:plains" });
        let flat = json!({
            "type": "test:tall",
            "generator": {
                "type": "minecraft:flat",
                "settings": { "biome": "minecraft:plains", "layers": [] }
            }
        });
        let definitions = HashMap::from([
            ("test:flat".to_owned(), flat),
            (
                "test:noise".to_owned(),
                noise("minecraft:nether", plains.clone()),
            ),
            ("test:settings".to_owned(), noise("test:own", plains)),
            (
                "test:biomes".to_owned(),
                noise(
                    "minecraft:nether",
                    json!({ "type": "minecraft:checkerboard" }),
                ),
            ),
            ("test:broken".to_owned(), json!({ "type": "test:tall" })),
            // The server does not open the End.
            ("minecraft:the_end".to_owned(), json!({})),
        ]);
        let resolved = resolve(saved.clone(), definitions, &[Dimension::OVERWORLD])
            .expect("a dimension of a data pack never stops the server");

        let mut names: Vec<_> = resolved.keys().map(String::as_str).collect();
        names.retain(|name| !saved.contains_key(*name));
        names.sort_unstable();
        assert_eq!(names, ["test:flat", "test:noise"]);
        assert_eq!(resolved["test:noise"].dimension_type, "test:tall");
    }

    /// Writes a pack with a type that is the one of the overworld with another height.
    fn write_type(world: &Path, name: &str, min_y: i32, height: i32) {
        let vanilla = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/datapack/data/minecraft/dimension_type/overworld.json"
        );
        let mut definition: Value =
            serde_json::from_str(&std::fs::read_to_string(vanilla).unwrap()).unwrap();
        definition["min_y"] = min_y.into();
        definition["height"] = height.into();
        definition["logical_height"] = height.into();
        write_to_pack(world, "dimension_type", name, &definition);
    }

    fn write_to_pack(world: &Path, folder: &str, name: &str, value: &Value) {
        let pack = world.join("datapacks/heights");
        let (namespace, name) = name.split_once(':').unwrap();
        let folder = pack.join("data").join(namespace).join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let metadata = json!({ "pack": { "description": "", "min_format": 1, "max_format": 999 } });
        std::fs::write(pack.join("pack.mcmeta"), metadata.to_string()).unwrap();
        std::fs::write(folder.join(name).with_extension("json"), value.to_string()).unwrap();
    }

    fn heights(world: &World) -> (i32, i32) {
        (world.dimension.min_y, world.dimension.height)
    }

    /// Generates a chunk with a diamond block at `y`, and saves it when the server stops.
    async fn place_block(world: &Arc<World>, y: i32) {
        let pos = BlockPos::new(1, y, 1);
        let chunk = Vector2::new(0, 0);
        // A chunk that nobody holds can unload at any time.
        world.hold_chunk(chunk);
        world.level.get_or_fetch_chunk(chunk, |_| ()).await;
        let diamonds = Block::DIAMOND_BLOCK.default_state.id;
        world.set_block_state(&pos, diamonds, BlockFlags::empty());
        assert_eq!(world.get_block(&pos), &Block::DIAMOND_BLOCK);
    }

    async fn saved_block(world: &Arc<World>, y: i32) -> &'static Block {
        let chunk = Vector2::new(0, 0);
        world.hold_chunk(chunk);
        let sections = world.level.get_or_fetch_chunk(chunk, |chunk| {
            (chunk.section.min_y, chunk.section.count as i32 * 16)
        });
        assert_eq!(sections.await, heights(world));
        world.get_block(&BlockPos::new(1, y, 1))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_world_of_a_data_pack_has_the_height_of_its_type() {
        let folder = tempfile::tempdir().unwrap();
        write_type(folder.path(), "test:tall", -512, 1536);
        let layer = json!([{ "block": "minecraft:stone", "height": 1 }]);
        write_to_pack(
            folder.path(),
            "dimension",
            "test:tower",
            &json!({
                "type": "test:tall",
                "generator": {
                    "type": "minecraft:flat",
                    "settings": { "biome": "minecraft:plains", "layers": layer }
                }
            }),
        );
        for run in 0..2 {
            let server = test_support::server(&folder).await.unwrap();
            let tower = Dimension::from_name("test:tower").expect("the server opens the world");
            let world = server.get_loaded_world(tower).unwrap();
            assert_eq!(world.dimension.type_name, "test:tall");
            assert_eq!(world.dimension.type_id, Dimension::BUILT_IN.len() as u16);
            assert_eq!(heights(&world), (-512, 1536));
            if run == 0 {
                place_block(&world, 1023).await;
            }
            assert_eq!(saved_block(&world, 1023).await, &Block::DIAMOND_BLOCK);
            assert_eq!(world.get_block(&BlockPos::new(1, -512, 1)), &Block::STONE);
            server.shutdown().await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_saved_world_keeps_its_height() {
        let folder = tempfile::tempdir().unwrap();
        let server = test_support::server(&folder).await.unwrap();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        place_block(&world, 319).await;
        server.shutdown().await;

        // A smaller world would lose blocks, and the chunks of a larger one would not fit.
        for (min_y, height) in [(0, 256), (-512, 1536)] {
            write_type(folder.path(), "minecraft:overworld", min_y, height);
            // Worlds from before the server remembered the height have to keep it, too.
            let remembered = folder
                .path()
                .join("dimensions/minecraft/overworld/data/minecraft/puffkin_dimension_height.dat");
            for forget in [false, true] {
                if forget {
                    std::fs::remove_file(&remembered).unwrap();
                }
                let server = test_support::server(&folder).await.unwrap();
                let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
                assert_eq!(heights(&world), (-64, 384));
                assert_eq!(saved_block(&world, 319).await, &Block::DIAMOND_BLOCK);

                let dimension = &world.dimension;
                assert_eq!(dimension.type_name, "minecraft:overworld/-64/384");
                let entry = server
                    .datapack_manager
                    .get_dynamic_registry_entry_data(dimension_type::REGISTRY, dimension.type_name)
                    .expect("clients get the type with the height of the world");
                let mut entry = std::io::Cursor::new(entry);
                let mut reader = NbtReadHelperJava::new(NbtStreamReader(&mut entry));
                let entry = Nbt::read_unnamed(&mut reader).unwrap().root_tag;
                let entry = ["min_y", "height"].map(|key| entry.get_int(key));
                assert_eq!(entry, [Some(-64), Some(384)]);
                server.shutdown().await;
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_world_without_chunks_takes_the_height_of_its_type() {
        let folder = tempfile::tempdir().unwrap();
        write_type(folder.path(), "minecraft:overworld", -512, 1536);
        let server = test_support::server(&folder).await.unwrap();
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        assert_eq!(heights(&world), (-512, 1536));
        assert_eq!(world.dimension.type_id, 0);
        assert_eq!(saved_block(&world, 1000).await, &Block::AIR);
        server.shutdown().await;
    }
}
