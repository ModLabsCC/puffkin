#![allow(dead_code)]

pub(crate) mod biome;
pub mod blender;
pub mod block_predicate;
pub mod block_shape;
pub mod block_state_provider;
pub mod carver;
pub mod feature;
mod feature_order;
pub mod generator;
pub mod height_limit;
pub mod height_provider;
pub mod noise;
pub mod positions;
pub mod proto_chunk;
pub mod proto_chunk_test;
pub mod rule;
pub mod structure;
pub(crate) mod surface;

use std::sync::Arc;

use crate::world_info::{BiomeSource, FlatPresetSettings};
use generator::{VanillaGenerator, WorldGenerator, flat::FlatGenerator};
use puffkin_data::dimension::Dimension;
use puffkin_util::{
    random::{
        RandomDeriver, RandomDeriverImpl, RandomImpl, RandomSource,
        legacy_rand::LegacyRand,
        xoroshiro128::{Xoroshiro, XoroshiroSplitter},
    },
    world_seed::Seed,
};

#[must_use]
pub fn get_world_gen(seed: Seed, dimension: Dimension) -> Box<WorldGenerator> {
    get_world_gen_with_settings(seed, dimension, None, None)
}

#[must_use]
pub fn get_world_gen_with_settings(
    seed: Seed,
    dimension: Dimension,
    generator_settings: Option<&str>,
    biome_source: Option<&BiomeSource>,
) -> Box<WorldGenerator> {
    Box::new(WorldGenerator::Noise(Arc::new(
        VanillaGenerator::new_with_all_settings(
            seed,
            dimension,
            generator_settings,
            biome_source,
            None,
        ),
    )))
}

#[must_use]
pub fn get_flat_world_gen(
    seed: Seed,
    dimension: Dimension,
    settings: &FlatPresetSettings,
) -> Box<WorldGenerator> {
    Box::new(WorldGenerator::Flat(Box::new(FlatGenerator::new(
        seed, dimension, settings,
    ))))
}

/// Vanilla `WorldGenRegion.WORLDGEN_REGION_RANDOM`.
const REGION_RANDOM: &str = "minecraft:worldgen_region_random";

pub struct GlobalRandomConfig {
    pub seed: u64,
    pub legacy_random_source: bool,
    pub base_random_deriver: XoroshiroSplitter,
    aquifer_random_deriver: XoroshiroSplitter,
    pub ore_random_deriver: XoroshiroSplitter,
    region_random_deriver: RandomDeriver,
}

impl GlobalRandomConfig {
    #[must_use]
    pub fn new(seed: u64, legacy_random_source: bool) -> Self {
        let random_deriver = Xoroshiro::from_seed(seed).next_splitter();

        let aquifer_deriver = random_deriver
            .split_string("minecraft:aquifer")
            .next_splitter();
        let ore_deriver = random_deriver.split_string("minecraft:ore").next_splitter();
        let region_deriver = if legacy_random_source {
            LegacyRand::from_seed(seed)
                .next_splitter()
                .split_string(REGION_RANDOM)
                .next_splitter()
        } else {
            RandomDeriver::Xoroshiro(random_deriver.split_string(REGION_RANDOM).next_splitter())
        };
        Self {
            seed,
            legacy_random_source,
            base_random_deriver: random_deriver,
            aquifer_random_deriver: aquifer_deriver,
            ore_random_deriver: ore_deriver,
            region_random_deriver: region_deriver,
        }
    }

    #[must_use]
    pub const fn seed(&self) -> u64 {
        self.seed
    }

    /// Vanilla `WorldGenRegion.random` of the region around a chunk.
    #[must_use]
    pub fn region_random(&self, chunk_x: i32, chunk_z: i32) -> RandomSource {
        let x = section_coords::section_to_block(chunk_x);
        let z = section_coords::section_to_block(chunk_z);
        match &self.region_random_deriver {
            RandomDeriver::Xoroshiro(deriver) => deriver.split_pos(x, 0, z).into(),
            RandomDeriver::Legacy(deriver) => deriver.split_pos(x, 0, z).into(),
        }
    }
}

pub mod section_coords {
    #[inline]
    #[must_use]
    pub const fn block_to_section(coord: i32) -> i32 {
        coord >> 4
    }

    #[must_use]
    pub const fn get_offset_pos(chunk_coord: i32, offset: i32) -> i32 {
        section_to_block(chunk_coord) + offset
    }

    #[inline]
    #[must_use]
    pub const fn section_to_block(coord: i32) -> i32 {
        coord << 4
    }
}

pub mod biome_coords {
    #[inline]
    #[must_use]
    pub const fn from_block(coord: i32) -> i32 {
        coord >> 2
    }

    #[inline]
    #[must_use]
    pub const fn to_block(coord: i32) -> i32 {
        coord << 2
    }

    #[inline]
    #[must_use]
    pub const fn from_chunk(coord: i32) -> i32 {
        coord << 2
    }

    #[inline]
    #[must_use]
    pub const fn to_chunk(coord: i32) -> i32 {
        coord >> 2
    }
}

#[derive(PartialEq, Eq)]
pub enum Direction {
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}
