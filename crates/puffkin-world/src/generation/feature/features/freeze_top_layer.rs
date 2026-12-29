use crate::generation::proto_chunk::GenerationCache;
use crate::lighting::engine::{BlockLightProvider, LightProvider};
use puffkin_data::block_properties::{
    BlockProperties, GrassBlockLikeProperties, SnowLikeProperties,
};
use puffkin_data::tag;
use puffkin_data::{Block, BlockId, BlockState, BlockStateId};
use puffkin_util::biome::Weather;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomGenerator;

/// Block light at which snow and ice no longer form.
const MELTING_LIGHT: u8 = 10;

#[derive(Debug)]
pub struct FreezeTopLayerFeature;

impl FreezeTopLayerFeature {
    pub fn generate<T: GenerationCache>(
        chunk: &mut T,
        _min_y: i16,
        _height: u16,
        _feature_name: puffkin_data::placed_feature::PlacedFeature,
        _random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        for x in pos.0.x..pos.0.x + 16 {
            for z in pos.0.z..pos.0.z + 16 {
                let y = chunk.top_motion_blocking_block_height_exclusive(x, z);
                let top_pos = BlockPos::new(x, y, z);
                let below_pos = top_pos.down();
                let weather = &chunk.get_biome_for_terrain_gen(x, y, z).weather;

                if should_freeze(chunk, weather, &below_pos) {
                    chunk.set_block_state(&below_pos.0, Block::ICE.default_state);
                }

                if should_snow(chunk, weather, &top_pos) {
                    chunk.set_block_state(&top_pos.0, Block::SNOW.default_state);

                    let below = GenerationCache::get_block_state(chunk, &below_pos.0);
                    let below_block = below.to_block_id();
                    if GrassBlockLikeProperties::handles_block_id(below_block) {
                        let mut props = GrassBlockLikeProperties::from_state_id(below);
                        props.snowy = true;
                        let snowy = props.to_state_id(below_block.to_block());
                        chunk.set_block_state(&below_pos.0, snowy.to_state());
                    }
                }
            }
        }

        true
    }
}

// Vanilla `Biome.shouldFreeze` without the check for neighbouring water.
pub(super) fn should_freeze<T: GenerationCache>(
    chunk: &T,
    weather: &Weather,
    pos: &BlockPos,
) -> bool {
    !weather.warm_enough_to_rain(pos.0.x, pos.0.y, pos.0.z, chunk.get_sea_level())
        && block_light_at(chunk, pos) < MELTING_LIGHT
        && GenerationCache::get_block_state(chunk, &pos.0) == Block::WATER.default_state.id
}

// Vanilla `Biome.shouldSnow`.
fn should_snow<T: GenerationCache>(chunk: &T, weather: &Weather, pos: &BlockPos) -> bool {
    if !weather.has_precipitation()
        || weather.warm_enough_to_rain(pos.0.x, pos.0.y, pos.0.z, chunk.get_sea_level())
        || chunk.out_of_height(pos.0.y as i16)
        || block_light_at(chunk, pos) >= MELTING_LIGHT
    {
        return false;
    }
    let state = GenerationCache::get_block_state(chunk, &pos.0);
    (state.to_state().is_air() || state.to_block_id() == BlockId::SNOW)
        && snow_can_survive_on(GenerationCache::get_block_state(chunk, &pos.down().0))
}

// Vanilla `SnowLayerBlock.canSurvive`.
fn snow_can_survive_on(below: BlockStateId) -> bool {
    let block = below.to_block_id();
    !block.has_tag(tag::Block::MINECRAFT_CANNOT_SUPPORT_SNOW_LAYER)
        && (block.has_tag(tag::Block::MINECRAFT_SUPPORT_OVERRIDE_SNOW_LAYER)
            || is_top_face_full(below.to_state())
            || is_full_snow_layer(below))
}

// `Block.isFaceFull` equivalent: the union of the collision shapes
// must fully cover the top face (per-shape checks miss multipart blocks
// whose boxes only cover it together).
fn is_top_face_full(state: &BlockState) -> bool {
    let mut boxes = Vec::new();
    let mut xs = vec![0.0, 1.0];
    let mut zs = vec![0.0, 1.0];
    for shape in state.get_block_collision_shapes() {
        if shape.max.y < 1.0 {
            continue;
        }
        let (x0, x1) = (shape.min.x.max(0.0), shape.max.x.min(1.0));
        let (z0, z1) = (shape.min.z.max(0.0), shape.max.z.min(1.0));
        if x0 < x1 && z0 < z1 {
            xs.push(x0);
            xs.push(x1);
            zs.push(z0);
            zs.push(z1);
            boxes.push((x0, x1, z0, z1));
        }
    }
    if boxes.is_empty() {
        return false;
    }
    xs.sort_by(f64::total_cmp);
    zs.sort_by(f64::total_cmp);
    xs.dedup();
    zs.dedup();
    xs.windows(2).all(|xw| {
        zs.windows(2).all(|zw| {
            boxes
                .iter()
                .any(|&(x0, x1, z0, z1)| x0 <= xw[0] && xw[1] <= x1 && z0 <= zw[0] && zw[1] <= z1)
        })
    })
}

// Vanilla's `SnowLayerBlock.canSurvive` also accepts a full eight-layer snow
// block as support, even though its collision shape is only 7/8 blocks tall.
fn is_full_snow_layer(state: BlockStateId) -> bool {
    state.to_block_id() == BlockId::SNOW && SnowLikeProperties::from_state_id(state).layers == 8
}

/// Block light at a world position during generation. Sections without
/// computed light read as 0, matching vanilla worldgen behavior.
fn block_light_at<T: GenerationCache>(chunk: &T, pos: &BlockPos) -> u8 {
    let (x, y, z) = (pos.0.x, pos.0.y, pos.0.z);
    let Some(proto) = chunk.get_chunk(x >> 4, z >> 4) else {
        return 0;
    };
    let Ok(section_idx) = usize::try_from((y - i32::from(proto.bottom_y())) / 16) else {
        return 0;
    };
    BlockLightProvider::get_light_proto(
        proto,
        section_idx,
        (x & 15) as usize,
        (y & 15) as usize,
        (z & 15) as usize,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generation::generator::{GeneratorInit, VanillaGenerator, WorldGenerator};
    use crate::generation::proto_chunk::ProtoChunk;
    use puffkin_data::chunk::Biome;
    use puffkin_data::dimension::Dimension;
    use puffkin_data::placed_feature::PlacedFeature;
    use puffkin_util::math::vector3::Vector3;
    use puffkin_util::random::RandomGenerator;
    use puffkin_util::random::legacy_rand::LegacyRand;
    use puffkin_util::world_seed::Seed;

    const GROUND_Y: i32 = 63;
    const TOP_Y: i32 = GROUND_Y + 1;

    fn snowy_test_chunk() -> ProtoChunk {
        let world_gen = WorldGenerator::Noise(std::sync::Arc::new(VanillaGenerator::new(
            Seed(42),
            Dimension::OVERWORLD,
        )));
        let mut chunk = ProtoChunk::new(0, 0, &world_gen);
        chunk.flat_biome_map.fill(Biome::SNOWY_PLAINS.id);
        chunk
    }

    fn run_freeze(chunk: &mut ProtoChunk) {
        let mut random = RandomGenerator::Legacy(LegacyRand::from_seed(42));
        FreezeTopLayerFeature::generate(
            chunk,
            -64,
            384,
            PlacedFeature::FreezeTopLayer,
            &mut random,
            BlockPos::new(0, 0, 0),
        );
    }

    fn top_state_id(chunk: &ProtoChunk, x: i32) -> puffkin_data::BlockStateId {
        assert_eq!(
            chunk.top_motion_blocking_block_height_exclusive(x, 0),
            TOP_Y,
            "test setup is wrong: expected ground top at Y={TOP_Y}",
        );
        GenerationCache::get_block_state(chunk, &Vector3::new(x, TOP_Y, 0))
    }

    #[test]
    fn snow_placement_rules() {
        let mut chunk = snowy_test_chunk();
        // Solid floor everywhere so every column has a sane heightmap;
        // per-case ground blocks below.
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_block_state(x, GROUND_Y, z, Block::STONE.default_state);
            }
        }
        chunk.set_block_state(1, GROUND_Y, 0, Block::OAK_SLAB.default_state);
        chunk.set_block_state(2, GROUND_Y, 0, Block::SOUL_SAND.default_state);

        // Bright block light above one column only (light sections span the
        // whole chunk, so set a single nibble): snow must refuse to form there.
        let bright_section = ((TOP_Y - i32::from(chunk.bottom_y())) / 16) as usize;
        chunk.light.block_light[bright_section].set(3, (TOP_Y & 15) as usize, 0, 15);

        run_freeze(&mut chunk);

        // Full face + dark: places.
        assert_eq!(top_state_id(&chunk, 0), Block::SNOW.default_state.id,);
        // Non-full face without override (slab): refuses.
        assert!(
            top_state_id(&chunk, 1).to_state().is_air(),
            "snow must not form on a slab",
        );
        // Non-full face with override tag (soul sand): places.
        assert_eq!(top_state_id(&chunk, 2), Block::SNOW.default_state.id,);
        // Full face but bright: refuses.
        assert!(
            top_state_id(&chunk, 3).to_state().is_air(),
            "snow must not form at block light >= 10",
        );
    }

    #[test]
    fn full_snow_layer_supports_snow() {
        let mut chunk = snowy_test_chunk();
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_block_state(x, GROUND_Y, z, Block::STONE.default_state);
            }
        }
        // A full eight-layer snow block is only 7/8 blocks tall, so the
        // face-full check rejects it; vanilla accepts it anyway.
        let snow_8 = SnowLikeProperties { layers: 8 }.to_state_id(&Block::SNOW);
        chunk.set_block_state(4, GROUND_Y, 0, snow_8.to_state());
        chunk.flat_motion_blocking_height_map
            [ProtoChunk::local_position_to_height_map_index(4, 0)] = GROUND_Y as i16;

        run_freeze(&mut chunk);

        assert_eq!(
            top_state_id(&chunk, 4),
            Block::SNOW.default_state.id,
            "snow must form on a full eight-layer snow block",
        );
    }

    #[test]
    fn partial_snow_layer_does_not_support_snow() {
        let mut chunk = snowy_test_chunk();
        for x in 0..16 {
            for z in 0..16 {
                chunk.set_block_state(x, GROUND_Y, z, Block::STONE.default_state);
            }
        }
        let snow_4 = SnowLikeProperties { layers: 4 }.to_state_id(&Block::SNOW);
        chunk.set_block_state(4, GROUND_Y, 0, snow_4.to_state());
        chunk.flat_motion_blocking_height_map
            [ProtoChunk::local_position_to_height_map_index(4, 0)] = GROUND_Y as i16;

        run_freeze(&mut chunk);

        assert!(
            top_state_id(&chunk, 4).to_state().is_air(),
            "snow must not form on a partial snow layer",
        );
    }
}
