use puffkin_data::block_properties::is_air;
use puffkin_data::{Block, BlockDirection, BlockStateId};
use puffkin_util::HeightMap;
use std::iter;

use puffkin_util::biome::FOLIAGE_NOISE;
use puffkin_util::math::int_provider::IntProvider;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::random::{RandomGenerator, RandomImpl};

use crate::generation::block_predicate::BlockPredicate;
use crate::generation::height_provider::HeightProvider;
use crate::generation::proto_chunk::GenerationCache;
use crate::world::WorldPortalExt;

use super::configured_features::{CONFIGURED_FEATURES, ConfiguredFeature};
use super::registry::FeatureRegistry;

pub static PLACED_FEATURES: FeatureRegistry<
    puffkin_data::placed_feature::PlacedFeature,
    PlacedFeature,
> = FeatureRegistry::new(build_placed_features);

#[derive(Debug)]
pub enum PlacedFeatureWrapper {
    Direct(PlacedFeature),
    Named(puffkin_data::placed_feature::PlacedFeature),
}

impl PlacedFeatureWrapper {
    #[must_use]
    pub fn get(&self) -> Option<&PlacedFeature> {
        match self {
            Self::Named(name) => PLACED_FEATURES.get(name),
            Self::Direct(feature) => Some(feature),
        }
    }

    /// Places it as a part of the feature with `feature_name`.
    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        min_y: i16,
        height: u16,
        feature_name: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let name = match self {
            Self::Named(name) => *name,
            Self::Direct(_) => feature_name,
        };
        self.get().is_some_and(|feature| {
            feature.generate(chunk, block_registry, min_y, height, name, random, pos)
        })
    }
}

#[derive(Debug)]
pub struct PlacedFeature {
    /// The name of the configuired feature
    pub feature: Feature,
    pub placement: Vec<PlacementModifier>,
}

#[derive(Debug)]
pub enum Feature {
    Named(puffkin_data::configured_feature::ConfiguredFeature),
    Inlined(Box<ConfiguredFeature>),
}

impl PlacedFeature {
    pub fn generate_in_proto_chunk(
        &self,
        chunk: &mut crate::ProtoChunk,
        block_registry: &dyn crate::world::WorldPortalExt,
        feature_name: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let min_y = chunk.generation_bottom_y();
        let height = chunk.generation_height();
        self.generate(
            chunk,
            block_registry,
            min_y,
            height,
            feature_name,
            random,
            pos,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn generate<T: GenerationCache>(
        &self,
        chunk: &mut T,
        block_registry: &dyn WorldPortalExt,
        min_y: i16,
        height: u16,
        feature_name: puffkin_data::placed_feature::PlacedFeature, // This placed feature
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let feature = match &self.feature {
            Feature::Named(name) => CONFIGURED_FEATURES.get(name),
            Feature::Inlined(feature) => Some(feature.as_ref()),
        };

        generate_with_modifiers(
            chunk,
            0,
            self.placement.len(),
            random,
            pos,
            &|chunk, modifier_index, random, pos| {
                self.placement[modifier_index].get_positions(
                    chunk,
                    block_registry,
                    min_y,
                    height,
                    feature_name,
                    random,
                    pos,
                )
            },
            &|chunk, random, pos| {
                feature.is_some_and(|feature| {
                    feature.generate(
                        chunk,
                        block_registry,
                        min_y,
                        height,
                        feature_name,
                        random,
                        pos,
                    )
                })
            },
        )
    }
}

/// The positions a placement modifier gives a feature.
pub enum Positions {
    /// One position any number of times.
    Same(iter::RepeatN<BlockPos>),
    Listed(std::vec::IntoIter<BlockPos>),
}

impl Positions {
    fn one(pos: BlockPos) -> Self {
        Self::Same(iter::repeat_n(pos, 1))
    }

    fn none() -> Self {
        Self::Same(iter::repeat_n(BlockPos::ZERO, 0))
    }
}

impl From<Option<BlockPos>> for Positions {
    fn from(pos: Option<BlockPos>) -> Self {
        pos.map_or_else(Self::none, Self::one)
    }
}

impl Iterator for Positions {
    type Item = BlockPos;

    #[inline]
    fn next(&mut self) -> Option<BlockPos> {
        match self {
            Self::Same(positions) => positions.next(),
            Self::Listed(positions) => positions.next(),
        }
    }
}

fn generate_with_modifiers<T, P, G>(
    state: &mut T,
    modifier_index: usize,
    modifier_count: usize,
    random: &mut RandomGenerator,
    pos: BlockPos,
    get_positions: &P,
    generate: &G,
) -> bool
where
    P: Fn(&T, usize, &mut RandomGenerator, BlockPos) -> Positions,
    G: Fn(&mut T, &mut RandomGenerator, BlockPos) -> bool,
{
    if modifier_index == modifier_count {
        return generate(state, random, pos);
    }

    let positions = get_positions(state, modifier_index, random, pos);
    let mut generated = false;
    for next_pos in positions {
        if generate_with_modifiers(
            state,
            modifier_index + 1,
            modifier_count,
            random,
            next_pos,
            get_positions,
            generate,
        ) {
            generated = true;
        }
    }
    generated
}

#[derive(Debug)]
pub enum PlacementModifier {
    BlockPredicateFilter(BlockFilterPlacementModifier),
    RarityFilter(RarityFilterPlacementModifier),
    RandomChance(f32),
    SurfaceRelativeThresholdFilter(SurfaceThresholdFilterPlacementModifier),
    SurfaceWaterDepthFilter(SurfaceWaterDepthFilterPlacementModifier),
    Biome(BiomePlacementModifier),
    Count(CountPlacementModifier),
    NoiseBasedCount(NoiseBasedCountPlacementModifier),
    NoiseThresholdCount(NoiseThresholdCountPlacementModifier),
    CountOnEveryLayer(CountOnEveryLayerPlacementModifier),
    EnvironmentScan(EnvironmentScanPlacementModifier),
    Heightmap(HeightmapPlacementModifier),
    HeightRange(HeightRangePlacementModifier),
    InSquare(SquarePlacementModifier),
    RandomOffset(RandomOffsetPlacementModifier),
    Offset(OffsetPlacementModifier),
    FixedPlacement(Vec<BlockPos>),
    RandomlySelected(Vec<Self>),
    Cuboid(CuboidPlacementModifier),
}

impl PlacementModifier {
    #[expect(clippy::too_many_arguments)]
    pub fn get_positions<T: GenerationCache>(
        &self,
        chunk: &T,
        block_registry: &dyn WorldPortalExt,
        min_y: i16,
        height: u16,
        feature: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> Positions {
        match self {
            Self::BlockPredicateFilter(modifier) => {
                modifier.get_positions(block_registry, chunk, feature, random, pos)
            }
            Self::RandomChance(chance) => (random.next_f32() < *chance).then_some(pos).into(),
            Self::RarityFilter(modifier) => {
                modifier.get_positions(block_registry, chunk, feature, random, pos)
            }
            Self::SurfaceRelativeThresholdFilter(modifier) => {
                modifier.get_positions(block_registry, chunk, feature, random, pos)
            }
            Self::SurfaceWaterDepthFilter(modifier) => {
                modifier.get_positions(block_registry, chunk, feature, random, pos)
            }
            Self::Biome(modifier) => {
                modifier.get_positions(block_registry, chunk, feature, random, pos)
            }
            Self::Count(modifier) => modifier.get_positions(random, pos),
            Self::NoiseBasedCount(modifier) => modifier.get_positions(random, pos),
            Self::NoiseThresholdCount(modifier) => modifier.get_positions(random, pos),
            Self::CountOnEveryLayer(modifier) => modifier.get_positions(random, chunk, pos),
            Self::EnvironmentScan(modifier) => modifier.get_positions(chunk, block_registry, pos),
            Self::Heightmap(modifier) => modifier.get_positions(chunk, pos),
            Self::HeightRange(modifier) => modifier.get_positions(min_y, height, random, pos),
            Self::InSquare(_) => SquarePlacementModifier::get_positions(random, pos),
            Self::RandomOffset(modifier) => modifier.get_positions(random, pos),
            Self::Offset(modifier) => modifier.get_positions(random, pos),
            Self::FixedPlacement(positions) => {
                let chunk_pos = pos.chunk_position();
                let mut positions = positions.clone();
                positions.retain(|position| position.chunk_position() == chunk_pos);
                Positions::Listed(positions.into_iter())
            }
            Self::RandomlySelected(placements) => {
                let index = random.next_bounded_i32(placements.len() as i32) as usize;
                placements[index].get_positions(
                    chunk,
                    block_registry,
                    min_y,
                    height,
                    feature,
                    random,
                    pos,
                )
            }
            Self::Cuboid(modifier) => modifier.get_positions(random, pos),
        }
    }
}

#[derive(Debug)]
pub struct NoiseBasedCountPlacementModifier {
    pub to_count_ratio: i32,
    pub factor: f64,
    pub offset: f64,
}

impl CountPlacementModifierBase for NoiseBasedCountPlacementModifier {
    fn get_count(&self, _random: &mut RandomGenerator, pos: BlockPos) -> i32 {
        let noise =
            FOLIAGE_NOISE.sample(pos.0.x as f64 / self.factor, pos.0.z as f64 / self.factor);
        ((f64::from(noise) + self.offset) * f64::from(self.to_count_ratio)).ceil() as i32
    }
}

#[derive(Debug)]
pub struct NoiseThresholdCountPlacementModifier {
    pub noise_level: f64,
    pub below_noise: i32,
    pub above_noise: i32,
}

impl CountPlacementModifierBase for NoiseThresholdCountPlacementModifier {
    fn get_count(&self, _random: &mut RandomGenerator, pos: BlockPos) -> i32 {
        let noise = FOLIAGE_NOISE.sample(pos.0.x as f64 / 200.0, pos.0.z as f64 / 200.0);
        if f64::from(noise) < self.noise_level {
            self.below_noise
        } else {
            self.above_noise
        }
    }
}

#[derive(Debug)]
pub struct EnvironmentScanPlacementModifier {
    pub direction_of_search: BlockDirection,
    pub target_condition: BlockPredicate,
    pub allowed_search_condition: Option<BlockPredicate>,
    pub max_steps: i32,
}

impl EnvironmentScanPlacementModifier {
    pub fn get_positions<T: GenerationCache>(
        &self,
        chunk: &T,
        block_registry: &dyn WorldPortalExt,
        pos: BlockPos,
    ) -> Positions {
        let allowed_search_condition = self
            .allowed_search_condition
            .as_ref()
            .unwrap_or(&BlockPredicate::AlwaysTrue);

        if !allowed_search_condition.test(block_registry, chunk, &pos) {
            return Positions::none();
        }
        let mut pos = pos;
        for _ in 0..self.max_steps {
            if self.target_condition.test(block_registry, chunk, &pos) {
                return Positions::one(pos);
            }
            pos = pos.offset(self.direction_of_search.to_offset());

            if chunk.out_of_height(pos.0.y as i16) {
                return Positions::none();
            }

            if !allowed_search_condition.test(block_registry, chunk, &pos) {
                break;
            }
        }
        if self.target_condition.test(block_registry, chunk, &pos) {
            return Positions::one(pos);
        }

        Positions::none()
    }
}

#[derive(Debug)]
pub struct RandomOffsetPlacementModifier {
    pub xz_spread: IntProvider,
    pub y_spread: IntProvider,
}

impl RandomOffsetPlacementModifier {
    pub fn get_positions(&self, random: &mut RandomGenerator, pos: BlockPos) -> Positions {
        let x = pos.0.x + self.xz_spread.get(random);
        let y = pos.0.y + self.y_spread.get(random);
        let z = pos.0.z + self.xz_spread.get(random);
        Positions::one(BlockPos(Vector3::new(x, y, z)))
    }
}

#[derive(Debug)]
pub struct OffsetPlacementModifier {
    pub x: IntProvider,
    pub y: IntProvider,
    pub z: IntProvider,
}

impl OffsetPlacementModifier {
    pub fn get_positions(&self, random: &mut RandomGenerator, pos: BlockPos) -> Positions {
        let x = pos.0.x + self.x.get(random);
        let y = pos.0.y + self.y.get(random);
        let z = pos.0.z + self.z.get(random);
        Positions::one(BlockPos(Vector3::new(x, y, z)))
    }
}

#[derive(Debug)]
pub struct CuboidPlacementModifier {
    pub xz_size: IntProvider,
    pub y_size: IntProvider,
    pub include_edges: bool,
    pub include_interior: bool,
}

impl CuboidPlacementModifier {
    pub fn get_positions(&self, random: &mut RandomGenerator, pos: BlockPos) -> Positions {
        let height = self.y_size.get(random);
        let width = self.xz_size.get(random);
        let length = self.xz_size.get(random);
        let mut positions = Vec::new();
        for x in 0..width {
            for y in 0..height {
                for z in 0..length {
                    let faces = [(x, width), (y, height), (z, length)]
                        .into_iter()
                        .filter(|(offset, size)| *offset == 0 || *offset == size - 1)
                        .count();
                    if (self.include_edges || faces < 2) && (self.include_interior || faces > 0) {
                        positions.push(pos.add(x, y, z));
                    }
                }
            }
        }
        Positions::Listed(positions.into_iter())
    }
}

#[derive(Debug)]
pub struct CountOnEveryLayerPlacementModifier {
    pub count: IntProvider,
}

impl CountOnEveryLayerPlacementModifier {
    pub fn get_positions<T: GenerationCache>(
        &self,
        random: &mut RandomGenerator,
        chunk: &T,
        pos: BlockPos,
    ) -> Positions {
        let mut positions = Vec::new(); // Using a Vec to collect results, analogous to Stream.builder()
        let mut i = 0; // Represents the 'targetY' in findPos
        let mut bl;

        loop {
            bl = false;
            // Vanilla samples the count again for every position.
            let mut placed = 0;
            while placed < self.count.get(random) {
                placed += 1;
                let x = random.next_bounded_i32(16) + pos.0.x;
                let z = random.next_bounded_i32(16) + pos.0.z;
                let y = chunk.top_motion_blocking_block_height_exclusive(x, z);

                let n = Self::find_pos(chunk, x, y, z, i);

                if n == i32::MAX {
                    continue;
                }
                positions.push(BlockPos::new(x, n, z));
                bl = true;
            }
            i += 1;
            if !bl {
                break;
            }
        }
        Positions::Listed(positions.into_iter())
    }

    fn find_pos<T: GenerationCache>(chunk: &T, x: i32, y: i32, z: i32, target_y: i32) -> i32 {
        let mut mutable_pos = BlockPos::new(x, y, z);
        let mut found_count = 0;
        let mut current_block_state = GenerationCache::get_block_state(chunk, &mutable_pos.0);

        for j in (chunk.bottom_y() as i32 + 1..=y).rev() {
            mutable_pos.0.y = j - 1;
            let next_block_state = GenerationCache::get_block_state(chunk, &mutable_pos.0);

            if !Self::blocks_spawn(next_block_state)
                && Self::blocks_spawn(current_block_state)
                && next_block_state.to_block_id() != Block::BEDROCK
            {
                if found_count == target_y {
                    return mutable_pos.0.y + 1;
                }
                found_count += 1;
            }
            current_block_state = next_block_state;
        }
        i32::MAX
    }

    fn blocks_spawn(state: BlockStateId) -> bool {
        let block = state.to_block_id();
        is_air(state) || block == Block::WATER || block == Block::LAVA
    }
}

#[derive(Debug)]
pub struct BlockFilterPlacementModifier {
    pub predicate: BlockPredicate,
}

impl ConditionalPlacementModifier for BlockFilterPlacementModifier {
    fn should_place<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        _feature: puffkin_data::placed_feature::PlacedFeature,
        chunk: &T,
        _random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        self.predicate.test(block_registry, chunk, &pos)
    }
}

#[derive(Debug)]
pub struct SurfaceThresholdFilterPlacementModifier {
    pub heightmap: HeightMap,
    pub min_inclusive: Option<i32>,
    pub max_inclusive: Option<i32>,
}

impl ConditionalPlacementModifier for SurfaceThresholdFilterPlacementModifier {
    fn should_place<T: GenerationCache>(
        &self,
        _block_registry: &dyn WorldPortalExt,
        _feature: puffkin_data::placed_feature::PlacedFeature,
        chunk: &T,
        _random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let y = chunk.get_top_y(&self.heightmap, pos.0.x, pos.0.z);
        let min = y.saturating_add(self.min_inclusive.unwrap_or(i32::MIN));
        let max = y.saturating_add(self.max_inclusive.unwrap_or(i32::MAX));
        min <= pos.0.y && pos.0.y <= max
    }
}

#[derive(Debug)]
pub struct RarityFilterPlacementModifier {
    pub chance: u32,
}

impl ConditionalPlacementModifier for RarityFilterPlacementModifier {
    fn should_place<T: GenerationCache>(
        &self,
        _block_registry: &dyn WorldPortalExt,
        _feature: puffkin_data::placed_feature::PlacedFeature,
        _chunk: &T,
        random: &mut RandomGenerator,
        _pos: BlockPos,
    ) -> bool {
        random.next_f32() < 1.0 / self.chance as f32
    }
}

#[derive(Debug)]
pub struct SquarePlacementModifier;

impl SquarePlacementModifier {
    pub fn get_positions(random: &mut RandomGenerator, pos: BlockPos) -> Positions {
        let x = random.next_bounded_i32(16) + pos.0.x;
        let z = random.next_bounded_i32(16) + pos.0.z;
        Positions::one(BlockPos(Vector3::new(x, pos.0.y, z)))
    }
}

#[derive(Debug)]
pub struct CountPlacementModifier {
    pub count: IntProvider,
}

impl CountPlacementModifierBase for CountPlacementModifier {
    fn get_count(&self, random: &mut RandomGenerator, _pos: BlockPos) -> i32 {
        self.count.get(random)
    }
}

#[derive(Debug)]
pub struct SurfaceWaterDepthFilterPlacementModifier {
    pub max_water_depth: i32,
}

impl ConditionalPlacementModifier for SurfaceWaterDepthFilterPlacementModifier {
    fn should_place<T: GenerationCache>(
        &self,
        _block_registry: &dyn WorldPortalExt,
        _feature: puffkin_data::placed_feature::PlacedFeature,
        chunk: &T,
        _random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let world_top = chunk.top_block_height_exclusive(pos.0.x, pos.0.z);
        let ocean = chunk.ocean_floor_height_exclusive(pos.0.x, pos.0.z);
        world_top - ocean <= self.max_water_depth
    }
}

#[derive(Debug)]
pub struct BiomePlacementModifier;

impl ConditionalPlacementModifier for BiomePlacementModifier {
    fn should_place<T: GenerationCache>(
        &self,
        _block_registry: &dyn WorldPortalExt,
        this_feature: puffkin_data::placed_feature::PlacedFeature,
        chunk: &T,
        _random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let biome = chunk.get_biome_for_terrain_gen(pos.0.x, pos.0.y, pos.0.z);
        let added = chunk.get_center_chunk().added_features;

        biome
            .features
            .iter()
            .any(|step| step.contains(&this_feature))
            || added.contains(&this_feature)
    }
}

#[derive(Debug)]
pub struct HeightRangePlacementModifier {
    pub height: HeightProvider,
}

impl HeightRangePlacementModifier {
    pub fn get_positions(
        &self,
        min_y: i16,
        height: u16,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> Positions {
        let mut pos = pos;
        pos.0.y = self.height.get(random, min_y, height);
        Positions::one(pos)
    }
}

#[derive(Debug)]
pub struct HeightmapPlacementModifier {
    pub heightmap: HeightMap,
}

impl HeightmapPlacementModifier {
    pub fn get_positions<T: GenerationCache>(&self, chunk: &T, pos: BlockPos) -> Positions {
        let x = pos.0.x;
        let z = pos.0.z;
        let top = chunk.get_top_y(&self.heightmap, x, z);
        if top > i32::from(chunk.bottom_y()) {
            return Positions::one(BlockPos(Vector3::new(x, top, z)));
        }
        Positions::none()
    }
}

pub trait CountPlacementModifierBase {
    fn get_positions(&self, random: &mut RandomGenerator, pos: BlockPos) -> Positions {
        let count = self.get_count(random, pos).max(0); // Vanilla treats negative counts as 0, but `i32 as usize` in Rust would wrap.
        Positions::Same(iter::repeat_n(pos, count as usize))
    }

    fn get_count(&self, random: &mut RandomGenerator, pos: BlockPos) -> i32;
}

pub trait ConditionalPlacementModifier {
    fn get_positions<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &T,
        feature: puffkin_data::placed_feature::PlacedFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> Positions {
        if self.should_place(block_registry, feature, chunk, random, pos) {
            Positions::one(pos)
        } else {
            Positions::none()
        }
    }

    fn should_place<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        feature: puffkin_data::placed_feature::PlacedFeature,
        chunk: &T,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool;
}

// generated code is now placed alongside other codegen outputs
// in `src/generated` so it's easier to find when upgrading MC versions.
// the path is relative to this file (up two levels to reach `src`).

include!("../../../../puffkin-data/src/generated/placed_features_generated.rs");

#[cfg(test)]
mod tests {
    use puffkin_util::random::xoroshiro128::Xoroshiro;

    use super::*;

    #[test]
    fn modifier_candidates_interleave_with_feature_rng() {
        let seed = 0x5EED_CAFEu64;
        let mut expected_random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(seed));
        let expected = vec![
            (expected_random.next_i32(), expected_random.next_i32()),
            (expected_random.next_i32(), expected_random.next_i32()),
        ];

        let mut random = RandomGenerator::Xoroshiro(Xoroshiro::from_seed(seed));
        let mut generated = Vec::new();
        let result = generate_with_modifiers(
            &mut generated,
            0,
            2,
            &mut random,
            BlockPos::new(0, 0, 0),
            &|_, modifier_index, random, pos| -> Positions {
                match modifier_index {
                    0 => Positions::Listed(vec![pos, pos].into_iter()),
                    1 => Positions::one(BlockPos::new(random.next_i32(), 0, 0)),
                    _ => unreachable!(),
                }
            },
            &|generated, random, pos| {
                generated.push((pos.0.x, random.next_i32()));
                true
            },
        );

        assert!(result);
        assert_eq!(generated, expected);
    }
}
