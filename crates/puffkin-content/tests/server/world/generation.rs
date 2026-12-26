use rayon::prelude::*;

use super::generated_area::{BlockHash, GeneratedArea};
use puffkin_util::math::vector3::Vector3;

/// Chunks of vanilla 26.4.1: kind of world, seed, chunk x and z, hash of the blocks and what the
/// chunk is about. `world_sweep` writes the hashes of new recordings as `vanilla_hash`.
const CHUNKS: &str = "\
large_biomes 1 1 2 1011208531097555479 terrain at a cell border
nether 2 -200 300 14163926735529141219 nether fossils
nether 4 -18 -900 6498710571275359379 huge fungi
nether 7 -11 -12 9867553071968936891 a fortress
nether 7 24 2 17953612918116174459 a ruined portal in the nether
overworld 1 121 -340 7134724011075926267 underwater magma
overworld 4 90 -6997 2731703641877326432 a fossil
overworld 6 -38 2601 9201366471390943278 a warm ocean ruin
overworld 7 -207 156 12404578619750488415 poplars
overworld 7 -20 5 11426402495963188937 a cold ocean ruin
overworld 7 -119 -115 15191578598665792062 a ruined portal on a mountain
overworld 7 -111 -95 8087568834681851892 a mineshaft in badlands
overworld 7 -111 127 15519818995575795309 an ancient city
overworld 7 -93 -73 11595506395219101109 corals
overworld 7 -91 74 5892768753031790143 a stronghold
overworld 7 -67 -37 5255090171760828712 mangroves
overworld 7 -58 -127 1161089046157330038 bamboo and jungle trees
overworld 7 -45 83 2094331462054754648 trail ruins
overworld 7 -38 -48 170888416152880843 a village
overworld 7 -8 19 3177266559369568519 a shipwreck
overworld 7 21 72 2923718714956109285 icebergs
overworld 7 43 76 17539559846000302421 an igloo
overworld 7 85 -19 13572333113917161100 mossy boulders
overworld 7 195 127 3178312401235806016 a mansion
overworld 7 227 -187 15106115190139911828 huge mushrooms
overworld 7 257 211 3655707185663349423 pale oaks
overworld 8 -60 35 3695254931924972199 sculk patches
";

fn hash(kind: &str, seed: i64, x: i32, z: i32) -> u64 {
    let mut area = GeneratedArea::new(kind, seed).unwrap();
    area.generate(x, z, 1);
    let chunk = area.proto(x, z).unwrap();
    let mut hash = BlockHash::new();
    for y in 0..i32::from(chunk.height()) {
        for z in 0..16 {
            for x in 0..16 {
                let pos = Vector3::new(x, i32::from(chunk.bottom_y()) + y, z);
                hash.add(chunk.get_block_state(&pos).as_u16());
            }
        }
    }
    hash.0
}

#[test]
fn chunks_have_the_same_blocks_as_vanilla() {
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
