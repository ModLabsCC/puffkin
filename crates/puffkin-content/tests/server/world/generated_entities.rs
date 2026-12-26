use std::sync::{Arc, Weak};

use arc_swap::ArcSwap;
use puffkin_config::world::LevelConfig;
use puffkin_content::CONTENT;
use puffkin_core::world::{World, WorldPortal};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::world_seed::Seed;
use puffkin_world::chunk_system::StagedChunkEnum;
use puffkin_world::level::Level;
use puffkin_world::world_info::LevelData;

use super::generated_area::{GeneratedArea, world_of};

/// Entities that vanilla 26.4.1 creates with a chunk: kind of world, seed, chunk x and z, then the entity with its
/// position, its yaw and some of its data.
const ENTITIES: &str = "\
overworld 7 23 103 witch 370.50 66.00 1653.50 0.00
overworld 7 23 103 cat 370.50 66.00 1653.50 0.00 all_black royal
overworld 7 -90 -59 villager -1428.63 73.00 -935.28 138.82
overworld 7 -90 -59 cat -1427.40 74.00 -937.91 -63.18 persian royal
overworld 7 -90 -59 camel -1431.00 72.00 -937.00 90.00
overworld 7 -90 -59 iron_golem -1434.56 73.00 -939.55 270.00
overworld 7 -90 -59 villager -1433.28 73.00 -940.37 48.82
overworld 7 -90 -59 villager -1433.37 73.00 -937.72 318.82
overworld 7 71 -67 wolf 1149.00 80.00 -1066.00 202.17 pale angry
overworld 7 71 -67 wolf 1148.00 80.00 -1066.00 329.55 pale grumpy
overworld 7 71 -67 wolf 1146.00 80.00 -1065.00 322.44 pale cute
overworld 7 71 -67 wolf 1145.00 80.00 -1066.00 348.86 pale cute
overworld 7 53 39 rabbit 849.00 71.00 626.00 330.57 3
overworld 7 53 39 rabbit 849.00 71.00 626.00 136.39 3 baby
overworld 7 53 39 rabbit 848.49 72.00 633.00 98.14 3
overworld 7 53 39 rabbit 848.49 72.00 633.00 69.38 3 baby
nether 1 52 -58 strider 847.00 31.00 -918.00 225.77 with zombified_piglin
";

/// Generates a chunk with everything that comes with it.
fn entities(kind: &str, seed: i64, x: i32, z: i32) -> Vec<NbtCompound> {
    let folder = tempfile::tempdir().unwrap();
    let (dimension, generator) = world_of(kind).unwrap();
    let level = Level::from_root_folder_with_generator(
        &LevelConfig::default(),
        folder.path().to_path_buf(),
        seed,
        dimension.clone(),
        generator.as_ref(),
    )
    .unwrap();
    let world = Arc::new(World::load(
        level,
        Arc::new(ArcSwap::from_pointee(LevelData::default(Seed(seed as u64)))),
        dimension,
        (CONTENT.blocks)(),
        CONTENT.mobs,
        Weak::new(),
    ));
    let generator = world.level.world_gen();
    let mut area = GeneratedArea::with_portal(generator, Box::new(WorldPortal(world)));
    area.generate(x, z, 1);
    area.advance_all(x, z, 1, 1, StagedChunkEnum::Lighting);
    area.advance_all(x, z, 1, 0, StagedChunkEnum::Spawn);
    area.proto(x, z).unwrap().entities.clone()
}

fn describe(entity: &NbtCompound) -> String {
    let name = |name: &str| name.replace("minecraft:", "");
    let numbers = |key: &str| entity.get_list(key).unwrap().iter();
    let mut parts = vec![name(entity.get_string("id").unwrap())];
    parts.extend(numbers("Pos").map(|at| format!("{:.2}", at.extract_double().unwrap())));
    let yaw = numbers("Rotation").next().unwrap();
    parts.push(format!("{:.2}", yaw.extract_float().unwrap()));
    for key in ["variant", "sound_variant", "RabbitType"] {
        match entity.get(key) {
            Some(NbtTag::String(value)) => parts.push(name(value)),
            Some(NbtTag::Int(value)) => parts.push(value.to_string()),
            _ => {}
        }
    }
    if entity.get_int("Age").is_some_and(|age| age < 0) {
        parts.push("baby".into());
    }
    for rider in entity.get_list("Passengers").into_iter().flatten() {
        let rider = rider.extract_compound().unwrap();
        parts.push(format!("with {}", name(rider.get_string("id").unwrap())));
    }
    parts.join(" ")
}

#[tokio::test(flavor = "multi_thread")]
async fn chunks_have_the_entities_of_vanilla() {
    let mut chunks: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in ENTITIES.lines() {
        let (end, _) = line.match_indices(' ').nth(3).unwrap();
        let (chunk, entity) = (&line[..end], &line[end + 1..]);
        match chunks.last_mut() {
            Some((last, entities)) if *last == chunk => entities.push(entity),
            _ => chunks.push((chunk, vec![entity])),
        }
    }
    for (chunk, vanilla) in chunks {
        let fields: Vec<_> = chunk.split(' ').collect();
        let number = |index: usize| fields[index].parse().unwrap();
        let ours = entities(fields[0], i64::from(number(1)), number(2), number(3));
        let ours: Vec<_> = ours.iter().map(describe).collect();
        assert_eq!(ours, vanilla, "{chunk}");
    }
}
