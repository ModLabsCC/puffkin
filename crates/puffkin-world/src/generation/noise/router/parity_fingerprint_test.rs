use puffkin_data::noise_router::OVERWORLD_BASE_NOISE_ROUTER;
use puffkin_util::math::vector3::Vector3;

use crate::generation::GlobalRandomConfig;
use crate::generation::noise::router::chunk_density_function::ChunkNoiseFunctionBuilderOptions;
use crate::generation::noise::router::chunk_noise_router::ChunkNoiseRouter;
use crate::generation::noise::router::density_volume::{DensityBuffer, DensityVolume};
use crate::generation::noise::router::proto_noise_router::ProtoNoiseRouters;

const SEEDS: [u64; 4] = [0, 1, 42, 1_779_920_288_596_261_407];

/// Volumes that vanilla upscales in different ways: all blocks, a slice at a cell corner, steps
/// that divide a cell and steps that don't.
const VOLUMES: [DensityVolume; 4] = [
    DensityVolume::with_block_step(16, 384, 16, 32, -64, -48),
    DensityVolume::with_block_step(16, 1, 16, 32, 64, -48),
    DensityVolume::new(3, 40, 5, -7, -30, 11, 2, 4, 1),
    DensityVolume::new(3, 7, 2, 5, -61, 9, 3, 5, 7),
];

struct Fnv1a(u64);

impl Fnv1a {
    fn add(&mut self, value: f32) {
        for byte in value.to_bits().to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
}

fn fingerprint(
    sample: fn(&mut ChunkNoiseRouter, &Vector3<i32>) -> f32,
    sample_volume: fn(&mut ChunkNoiseRouter, &mut [f32], &DensityVolume),
) -> u64 {
    let mut hash = Fnv1a(0xcbf2_9ce4_8422_2325);
    for seed in SEEDS {
        let random_config = GlobalRandomConfig::new(seed, false);
        let proto_routers =
            ProtoNoiseRouters::generate(&OVERWORLD_BASE_NOISE_ROUTER, &random_config);
        let builder_options = ChunkNoiseFunctionBuilderOptions::new(Vec::new(), Vec::new(), None);
        let mut router = ChunkNoiseRouter::generate(&proto_routers.noise, &builder_options);

        for x in (-64..64).step_by(11) {
            for y in (-64..320).step_by(19) {
                for z in (-64..64).step_by(13) {
                    hash.add(sample(&mut router, &Vector3::new(x, y, z)));
                }
            }
        }
        for volume in VOLUMES {
            let mut buffer = DensityBuffer::acquire(&volume);
            sample_volume(&mut router, &mut buffer, &volume);
            buffer.iter().for_each(|value| hash.add(*value));
        }
    }
    hash.0
}

/// The expected values are the same hash over the samplers of vanilla 26.4.1.
#[test]
#[expect(
    clippy::redundant_closure_for_method_calls,
    reason = "the methods are not general enough over the lifetime of the router"
)]
fn overworld_densities_match_vanilla_bit_for_bit() {
    assert_eq!(
        [
            fingerprint(
                |r, pos| r.final_density(pos),
                |r, b, v| r.final_density_volume(b, v)
            ),
            fingerprint(
                |r, pos| r.vein_toggle(pos),
                |r, b, v| r.vein_toggle_volume(b, v)
            ),
            fingerprint(
                |r, pos| r.vein_ridged(pos),
                |r, b, v| r.vein_ridged_volume(b, v)
            ),
            fingerprint(|r, pos| r.vein_gap(pos), |r, b, v| r.vein_gap_volume(b, v)),
        ],
        [
            17_866_856_377_638_016_159,
            1_779_148_513_078_603_222,
            7_629_465_775_017_189_969,
            7_131_648_479_660_376_998,
        ]
    );
}
