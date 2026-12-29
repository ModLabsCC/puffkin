use std::collections::HashMap;

use puffkin_data::loaded_tags::HolderSet;
use puffkin_data::{Block, BlockDirection, BlockId, BlockState, BlockStateId, fluid::Fluid};
use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos, vector3::Vector3},
    random::{RandomGenerator, RandomImpl, legacy_rand::LegacyRand},
};

use crate::{
    block::BlockStateCodec,
    generation::{
        noise::{
            perlin::DoublePerlinNoiseSampler,
            router::density_volume::{DensityBuffer, DensityVolume},
        },
        proto_chunk::GenerationCache,
    },
    world::WorldPortalExt,
};

/// `FluidState.isFull`
const FULL_FLUID_LEVEL: i16 = 8;

#[derive(Debug)]
pub struct GeodeFeature {
    /* Block settings */
    pub filling_provider: crate::generation::block_state_provider::BlockStateProvider,
    pub inner_layer_provider: crate::generation::block_state_provider::BlockStateProvider,
    pub alternate_inner_layer_provider: crate::generation::block_state_provider::BlockStateProvider,
    pub middle_layer_provider: crate::generation::block_state_provider::BlockStateProvider,
    pub outer_layer_provider: crate::generation::block_state_provider::BlockStateProvider,
    pub inner_placements: Vec<BlockStateCodec>,
    pub cannot_replace: HolderSet,
    pub invalid_blocks: HolderSet,
    /* Layer settings */
    pub filling: f64,
    pub inner_layer: f64,
    pub middle_layer: f64,
    pub outer_layer: f64,
    /* Crack settings */
    pub generate_crack_chance: f64,
    pub base_crack_size: f64,
    pub crack_point_offset: i32,
    /* Other */
    pub use_potential_placements_chance: f64,
    pub use_alternate_layer0_chance: f64,
    pub placements_require_layer0_alternate: bool,
    pub outer_wall_distance: IntProvider,
    pub distribution_points: IntProvider,
    pub point_offset: IntProvider,
    pub min_gen_offset: i32,
    pub max_gen_offset: i32,
    pub noise_multiplier: f64,
    pub invalid_blocks_threshold: i32,
}

impl GeodeFeature {
    fn safe_set_block<T: GenerationCache>(&self, chunk: &mut T, pos: BlockPos, state: &BlockState) {
        let existing = GenerationCache::get_block_state(chunk, &pos.0).to_block_id();
        if !self.cannot_replace.contains(existing.as_u16()) {
            chunk.set_block_state(&pos.0, state);
        }
    }

    /// A crack opened next to a fluid, so the fluid has to flow into it.
    fn schedule_adjacent_fluids<T: GenerationCache>(chunk: &mut T, pos: BlockPos) {
        for direction in BlockDirection::all() {
            let adjacent = pos.offset(direction.to_offset()).0;
            let (fluid, _) = chunk.get_fluid_and_fluid_state(&adjacent);
            if fluid.id != Fluid::EMPTY.id
                && let Some(target) = chunk.get_chunk_mut(adjacent.x >> 4, adjacent.z >> 4)
            {
                target.schedule_fluid_tick(adjacent.x, adjacent.y, adjacent.z, fluid);
            }
        }
    }

    fn has_property(codec: &BlockStateCodec, property: puffkin_data::PropertyKey) -> bool {
        let state = codec.get_state();
        // Obtain the block corresponding to this state id
        let block = Block::from_state_id(state.id);
        block.property_slot(property).is_some()
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_lines)]
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        _min_y: i16,
        _height: u16,
        _feature_name: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let origin = pos;
        let num_points = self.distribution_points.get(random);
        let noise = DoublePerlinNoiseSampler::new(
            &mut LegacyRand::from_seed(chunk.get_center_chunk().world_seed),
            -4,
            &[1.0],
            false,
        );

        let mut points: Vec<(BlockPos, i32)> = Vec::with_capacity(num_points as usize);
        let mut crack_points: Vec<BlockPos> = Vec::new();
        let crack_size_adjustment = num_points as f64 / (self.outer_wall_distance.get_max() as f64);
        let inner_air = 1.0 / self.filling.sqrt();
        let innermost_block_layer = 1.0 / (self.inner_layer + crack_size_adjustment).sqrt();
        let inner_crust = 1.0 / (self.middle_layer + crack_size_adjustment).sqrt();
        let outer_crust = 1.0 / (self.outer_layer + crack_size_adjustment).sqrt();
        let crack_size = 1.0
            / (self.base_crack_size
                + random.next_f64() / 2.0
                + if num_points > 3 {
                    crack_size_adjustment
                } else {
                    0.0
                })
            .sqrt();
        let should_generate_crack = f64::from(random.next_f32()) < self.generate_crack_chance;
        let mut num_invalid_points = 0;

        // Sample distribution points; bail out early if too many fall into invalid blocks
        for _ in 0..num_points {
            let x = self.outer_wall_distance.get(random);
            let y = self.outer_wall_distance.get(random);
            let z = self.outer_wall_distance.get(random);
            let p = origin.add(x, y, z);
            let state = GenerationCache::get_block_state(chunk, &p.0);
            if state.to_state().is_air()
                || self.invalid_blocks.contains(state.to_block_id().as_u16())
            {
                num_invalid_points += 1;
                if num_invalid_points > self.invalid_blocks_threshold {
                    return false;
                }
            }
            let offset = self.point_offset.get(random);
            points.push((p, offset));
        }

        if should_generate_crack {
            let offset_index = random.next_bounded_i32(4);
            let crack_offset = num_points * 2 + 1;
            match offset_index {
                0 => {
                    crack_points.push(origin.add(crack_offset, 7, 0));
                    crack_points.push(origin.add(crack_offset, 5, 0));
                    crack_points.push(origin.add(crack_offset, 1, 0));
                }
                1 => {
                    crack_points.push(origin.add(0, 7, crack_offset));
                    crack_points.push(origin.add(0, 5, crack_offset));
                    crack_points.push(origin.add(0, 1, crack_offset));
                }
                2 => {
                    crack_points.push(origin.add(crack_offset, 7, crack_offset));
                    crack_points.push(origin.add(crack_offset, 5, crack_offset));
                    crack_points.push(origin.add(crack_offset, 1, crack_offset));
                }
                _ => {
                    crack_points.push(origin.add(0, 7, 0));
                    crack_points.push(origin.add(0, 5, 0));
                    crack_points.push(origin.add(0, 1, 0));
                }
            }
        }

        let mut potential_crystal_placements: Vec<BlockPos> = Vec::new();

        let min = origin.add(
            self.min_gen_offset,
            self.min_gen_offset,
            self.min_gen_offset,
        );
        let max = origin.add(
            self.max_gen_offset,
            self.max_gen_offset,
            self.max_gen_offset,
        );

        let size = min.0.x.abs_diff(max.0.x) as usize + 1;
        let volume = DensityVolume::with_block_step(
            size,
            size,
            size,
            min.0.x.min(max.0.x),
            min.0.y.min(max.0.y),
            min.0.z.min(max.0.z),
        );
        let mut noises = DensityBuffer::acquire(&volume);
        noises.fill(0.0);
        noise.add_to_volume(&mut noises, &volume, 1.0, 1.0, 1.0);

        for point_inside in BlockPos::iterate(min, max) {
            let Vector3 { x, y, z } = point_inside.0;
            let noise_offset = volume.index_of_block(x, y, z).map_or(0.0, |index| {
                f64::from(noises[index]) * self.noise_multiplier
            });
            let inv_distance = |point: &BlockPos, offset: i32| {
                let distance = point_inside.0.squared_distance_to_vec(&point.0) + offset;
                1.0 / f64::from(distance).sqrt() + noise_offset
            };
            let dist_sum_shell: f64 = points
                .iter()
                .map(|(p, offset)| inv_distance(p, *offset))
                .sum();
            if dist_sum_shell < outer_crust {
                continue;
            }

            let provider = if dist_sum_shell >= inner_air {
                &self.filling_provider
            } else if should_generate_crack
                && crack_points
                    .iter()
                    .map(|p| inv_distance(p, self.crack_point_offset))
                    .sum::<f64>()
                    >= crack_size
            {
                self.safe_set_block(chunk, point_inside, BlockStateId::AIR.to_state());
                Self::schedule_adjacent_fluids(chunk, point_inside);
                continue;
            } else if dist_sum_shell >= innermost_block_layer {
                let use_alternate = f64::from(random.next_f32()) < self.use_alternate_layer0_chance;
                let provider = if use_alternate {
                    &self.alternate_inner_layer_provider
                } else {
                    &self.inner_layer_provider
                };
                let state = provider.get(random, point_inside, chunk, block_registry);
                self.safe_set_block(chunk, point_inside, state);
                if (!self.placements_require_layer0_alternate || use_alternate)
                    && f64::from(random.next_f32()) < self.use_potential_placements_chance
                {
                    potential_crystal_placements.push(point_inside);
                }
                continue;
            } else if dist_sum_shell >= inner_crust {
                &self.middle_layer_provider
            } else {
                &self.outer_layer_provider
            };
            let state = provider.get(random, point_inside, chunk, block_registry);
            self.safe_set_block(chunk, point_inside, state);
        }

        // Iterate through potential placements (these are the budding blocks)
        for crystal_pos in potential_crystal_placements {
            // Pick a random base placement codec for this budding block
            if let Some(base_codec) = self
                .inner_placements
                .get(random.next_bounded_i32(self.inner_placements.len() as i32) as usize)
            {
                for dir in &BlockDirection::all() {
                    let offset = dir.to_offset();
                    let place_pos = crystal_pos.add(offset.x, offset.y, offset.z);
                    let place_state = GenerationCache::get_block_state(chunk, &place_pos.0);
                    let (_, fluid_state) = chunk.get_fluid_and_fluid_state(&place_pos.0);

                    // `BuddingAmethystBlock.canClusterGrowAtState`
                    if place_state.to_state().is_air()
                        || (place_state.to_block_id() == BlockId::WATER
                            && fluid_state.level == FULL_FLUID_LEVEL)
                    {
                        let mut final_codec = base_codec.clone();

                        // Set facing based on direction
                        let dir_name = match dir {
                            puffkin_data::BlockDirection::Up => "up",
                            puffkin_data::BlockDirection::Down => "down",
                            puffkin_data::BlockDirection::North => "north",
                            puffkin_data::BlockDirection::South => "south",
                            puffkin_data::BlockDirection::East => "east",
                            puffkin_data::BlockDirection::West => "west",
                        };

                        if Self::has_property(&final_codec, puffkin_data::PropertyKey::Facing) {
                            final_codec
                                .properties
                                .get_or_insert_with(HashMap::new)
                                .insert("facing".to_string(), dir_name.to_string());
                        }

                        if Self::has_property(&final_codec, puffkin_data::PropertyKey::Waterlogged)
                        {
                            final_codec
                                .properties
                                .get_or_insert_with(HashMap::new)
                                .insert(
                                    "waterlogged".to_string(),
                                    fluid_state.is_source.to_string(),
                                );
                        }

                        let final_state = final_codec.get_state();
                        self.safe_set_block(chunk, place_pos, final_state);

                        // Only place one crystal per budding block per geode gen
                        break;
                    }
                }
            }
        }

        true
    }
}

#[cfg(test)]
mod tests {
    use puffkin_data::{
        Block, configured_feature::ConfiguredFeature as Key, dimension::Dimension,
        placed_feature::PlacedFeature,
    };
    use puffkin_util::{
        math::position::BlockPos,
        random::{RandomGenerator, xoroshiro128::Xoroshiro},
        world_seed::Seed,
    };

    use crate::{
        ProtoChunk,
        chunk_system::generation::tests::BlockRegistry,
        generation::{
            feature::configured_features::{CONFIGURED_FEATURES, ConfiguredFeature},
            get_world_gen,
        },
    };

    #[test]
    fn geodes_grow_in_solid_ground_only() {
        let generator = get_world_gen(Seed(1), Dimension::OVERWORLD);
        let Some(ConfiguredFeature::Geode(geode)) = CONFIGURED_FEATURES.get(&Key::AmethystGeode)
        else {
            panic!("the amethyst geode is missing");
        };
        let layers = [
            &Block::AMETHYST_BLOCK,
            &Block::CALCITE,
            &Block::SMOOTH_BASALT,
        ];
        for (ground, grows) in [(&Block::DEEPSLATE, true), (&Block::WATER, false)] {
            let mut chunk = ProtoChunk::new(0, 0, &generator);
            let blocks = || BlockPos::iterate(BlockPos::new(0, -16, 0), BlockPos::new(15, 16, 15));
            for pos in blocks() {
                chunk.set_block_state(pos.0.x, pos.0.y, pos.0.z, ground.default_state);
            }
            let placed = geode.generate(
                &mut chunk,
                &BlockRegistry,
                -64,
                384,
                PlacedFeature::AmethystGeode,
                &mut RandomGenerator::Xoroshiro(Xoroshiro::from_seed(0)),
                BlockPos::new(2, 0, 2),
            );
            assert_eq!(placed, grows, "in {}", ground.name);
            for layer in layers {
                let found =
                    blocks().any(|pos| chunk.get_block_state(&pos.0).to_block_id() == layer.id);
                assert_eq!(found, grows, "{} in {}", layer.name, ground.name);
            }
        }
    }
}
