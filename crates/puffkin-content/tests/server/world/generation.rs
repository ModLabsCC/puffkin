use rayon::prelude::*;

use super::generated_area::{ChunkHash, GeneratedArea, marks_and_ticks};
use puffkin_util::math::vector3::Vector3;

/// Chunks of vanilla 26.4.1: kind of world, seed, chunk x and z, hash of the blocks, marks and
/// ticks, and what the chunk is about. `world_sweep` writes the hashes of new recordings as `vanilla_hash`.
const CHUNKS: &str = "\
biome_lush_caves 1 1 0 2245451163689379562 the features of a single biome
biome_plains 1 -10 -120 14710230039381450074 a stronghold in a world with a single biome
flat 1 -19 -106 11307470582276756107 a stronghold under a flat world
flat_overworld 1 8 20 14278044974731810657 a lava lake in a flat world
flat_snowy_kingdom 1 17 7 2590892346788795293 a snow layer around a village
flat_the_void 1 0 0 17537561770161535088 the platform of the void
flat_water_world 1 15 -23 847802526959138508 a monument in a flat world
large_biomes 1 1 2 12573093873301565485 terrain at a cell border
nether 2 -200 300 4159173637445751878 nether fossils
nether 4 -18 -900 15714791156821808536 huge fungi
nether 7 -11 -12 562968085798718131 a fortress
nether 7 24 2 2542223417709430908 a ruined portal in the nether
overworld 1 121 -340 9269739245732472422 underwater magma
overworld 4 90 -6997 3780086142754352330 a fossil
overworld 6 -38 2601 14147508567271745783 a warm ocean ruin
overworld 7 -207 156 2202335997216239835 poplars
overworld 7 -20 5 3631277200394853395 a cold ocean ruin
overworld 7 -119 -115 3596716843422091780 a ruined portal on a mountain
overworld 7 -111 -95 11109527250374735383 a mineshaft in badlands
overworld 7 -111 127 6619046835766445251 an ancient city
overworld 7 -93 -73 1222414432163359479 corals
overworld 7 -91 74 10495824600498458613 a stronghold
overworld 7 -67 -37 5508568912611605727 mangroves
overworld 7 -58 -127 13661860719611347955 bamboo and jungle trees
overworld 7 -45 83 16440758476362302913 trail ruins
overworld 7 -38 -48 15449734972002328824 a village
overworld 7 -8 19 233964776737121432 a shipwreck
overworld 7 21 72 18391349767894931770 icebergs
overworld 7 43 76 12061142902859206129 an igloo
overworld 7 85 -19 3553155458820436445 mossy boulders
overworld 7 195 127 10750095143929736833 a mansion
overworld 7 227 -187 7802070375485731268 huge mushrooms
overworld 7 257 211 2944333734564297485 pale oaks
overworld 8 -60 35 554667046755453916 sculk patches
";

fn hash(kind: &str, seed: i64, x: i32, z: i32) -> u64 {
    let mut area = GeneratedArea::new(kind, seed).unwrap();
    area.generate(x, z, 1);
    let chunk = area.proto(x, z).unwrap();
    let mut hash = ChunkHash::new();
    for y in 0..i32::from(chunk.height()) {
        for z in 0..16 {
            for x in 0..16 {
                let pos = Vector3::new(x, i32::from(chunk.bottom_y()) + y, z);
                hash.add(&chunk.get_block_state(&pos).as_u16().to_be_bytes());
            }
        }
    }
    for (count, values) in marks_and_ticks(chunk) {
        hash.add(&count.to_be_bytes());
        hash.add(&values.to_be_bytes());
    }
    hash.0
}

#[test]
fn chunks_are_the_same_as_in_vanilla() {
    let chunks: Vec<_> = CHUNKS.lines().collect();
    let wrong: Vec<_> = chunks
        .into_par_iter()
        .filter(|chunk| {
            let fields: Vec<_> = chunk.splitn(6, ' ').collect();
            let number = |index: usize| fields[index].parse().unwrap();
            let ours = hash(fields[0], i64::from(number(1)), number(2), number(3));
            ours.to_string() != fields[4]
        })
        .collect();
    assert!(wrong.is_empty(), "these chunks differ: {wrong:#?}");
}
