use crate::generation::{
    generator::WorldGenerator,
    get_world_gen,
    noise::router::surface_height_sampler::{
        SurfaceHeightEstimateSampler, SurfaceHeightSamplerBuilderOptions,
    },
    proto_chunk::ProtoChunk,
    surface::{MaterialRuleContext, rule::try_apply_material_rule},
};
use puffkin_data::{
    Block,
    dimension::Dimension,
    material_rule::{MaterialCondition, MaterialRule},
    noise_parameter::DoublePerlinNoiseParameters,
};
use puffkin_util::world_seed::Seed;

const X: i32 = 100;
const Z: i32 = -200;

/// The sequence whose rules all test `noise`.
fn find_bands(
    rule: &'static MaterialRule,
    noise: &DoublePerlinNoiseParameters,
) -> Option<&'static MaterialRule> {
    match rule {
        MaterialRule::Sequence(sequence) => {
            let is_band = |rule: &MaterialRule| {
                matches!(rule, MaterialRule::Condition(condition)
                    if matches!(&condition.if_true, MaterialCondition::NoiseThreshold(threshold)
                        if threshold.noise.id == noise.id))
            };
            if sequence.sequence.iter().all(is_band) {
                return Some(rule);
            }
            sequence.sequence.iter().find_map(|r| find_bands(r, noise))
        }
        MaterialRule::Condition(condition) => find_bands(condition.then_run, noise),
        _ => None,
    }
}

/// Expected blocks from y -64 up to -1, printed by the rule evaluators of the vanilla 26.4.1
/// server for `overworld/ice_cave_bands` and `overworld/sulfur_cave_bands` with seed 0.
#[test]
fn cave_bands_change_with_height() {
    let world_gen = get_world_gen(
        Seed(0),
        Dimension::OVERWORLD,
        false,
        Vec::new(),
        String::new(),
    );
    let WorldGenerator::Noise(generator) = &*world_gen else {
        unreachable!()
    };
    let settings = generator.settings;
    let shape = &settings.shape;
    let mut chunk = ProtoChunk::new(X >> 4, Z >> 4, &world_gen);
    let mut heights = SurfaceHeightEstimateSampler::generate(
        &generator.base_router.surface_estimator,
        &SurfaceHeightSamplerBuilderOptions::new(
            i32::from(shape.min_y),
            i32::from(shape.max_y()),
            shape.vertical_cell_block_count() as usize,
        ),
    );
    let mut context = MaterialRuleContext::new(
        shape.min_y,
        shape.height,
        &generator.random_config.base_random_deriver,
        generator.random_config.legacy_random_source,
        generator.random_config.seed,
        &generator.terrain_cache.terrain_builder,
        &generator.terrain_cache.surface_noise,
        &generator.terrain_cache.secondary_noise,
        settings.sea_level,
    );
    context.init_horizontal(X, Z, (0, 0));

    for (noise, expected) in [
        (
            &DoublePerlinNoiseParameters::ICE_CAVE_GRADIENT,
            "...cciiiiiiiiiiiiiiiiiiiiiiiiccciiiiiiiiiiiicicccccccc.....cccii",
        ),
        (
            &DoublePerlinNoiseParameters::SULFUR_CAVE_GRADIENT,
            "..sssssssssssss...cccc..ccccccccccccccc..ssssss...ccc......cccc.",
        ),
    ] {
        let bands = find_bands(generator.surface_rule, noise).unwrap();
        let column: String = (-64..0)
            .map(|y| {
                context.init_vertical(1, 1, y, i32::MIN);
                try_apply_material_rule(bands, &mut chunk, &mut context, &mut heights).map_or(
                    '.',
                    |state| match Block::from_state_id(state.id).name {
                        "calcite" | "cinnabar" => 'c',
                        "packed_ice" => 'i',
                        "sulfur" => 's',
                        name => panic!("unexpected {name}"),
                    },
                )
            })
            .collect();
        assert_eq!(column, expected);
    }
}
