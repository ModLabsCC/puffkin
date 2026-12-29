#![expect(
    clippy::inline_always,
    reason = "`with_avx2!` only compiles code that is inlined for AVX2"
)]

use puffkin_data::{
    chunk::Biome,
    material_rule::{
        AboveYMaterialCondition, MaterialCondition, NoiseThresholdMaterialCondition,
        NotMaterialCondition, StoneDepthMaterialCondition, VerticalGradientMaterialCondition,
        WaterMaterialCondition,
    },
};
use puffkin_util::{
    math::{lerp2, vertical_surface_type::VerticalSurfaceType},
    random::{RandomImpl, xoroshiro128::XoroshiroSplitter},
    with_avx2,
};

use terrain::SurfaceTerrainBuilder;

use crate::{
    ProtoChunk,
    biome::cached_chunk_resolver::UniformBiomes,
    generation::{positions::chunk_pos, section_coords},
};

use super::{
    noise::perlin::DoublePerlinNoiseSampler,
    noise::router::{
        chunk_noise_router::ChunkVeinRouter,
        density_volume::{DensityBuffer, DensityVolume},
        proto_noise_router::DoublePerlinNoiseBuilder,
        surface_height_sampler::SurfaceHeightEstimateSampler,
    },
};

pub mod chunk_terrain_builder;
pub mod rule;
pub mod terrain;

pub struct MaterialRuleContext<'a> {
    pub min_y: i16,
    pub height: u16,
    pub random_deriver: &'a XoroshiroSplitter,
    pub legacy_random_source: bool,
    pub world_seed: u64,
    fluid_height: i32,
    pub block_pos_x: i32,
    pub block_pos_y: i32,
    pub block_pos_z: i32,
    pub biome: Option<&'a Biome>,
    pub(crate) surface_biomes:
        Option<&'a crate::chunk_system::generation_cache::SurfaceBiomeNeighborhood>,
    pub run_depth: i32,
    pub secondary_depth: f32,
    packed_chunk_pos: i64,
    estimated_surface_heights: [i32; 4],
    last_unique_horizontal_pos_value: i64,
    last_est_heiht_unique_horizontal_pos_value: i64,
    unique_horizontal_pos_value: i64,
    surface_min_y: i32,
    pub surface_noise: &'a DoublePerlinNoiseSampler,
    surface_noise_row: SurfaceNoiseRow,
    pub secondary_noise: &'a DoublePerlinNoiseSampler,
    pub stone_depth_below: i32,
    pub stone_depth_above: i32,
    pub terrain_builder: &'a SurfaceTerrainBuilder,
    pub sea_level: i32,
    surface_gradient: (i32, i32),
    /// The last samples of [`test_noise_threshold`], keyed by noise parameter id.
    ///
    /// For generated constants, `DoublePerlinNoiseParameters::id` uniquely identifies
    /// the complete parameter set; generated surface rules only reference those constants.
    /// They reference very few distinct noises, so a linear scan beats hashing here.
    noise_thresholds: Vec<ThresholdNoise<'a>>,
    pub(crate) uniform_biomes: Option<&'a UniformBiomes>,
    /// See [`Self::limit_run`].
    run_bottom: i32,
    pub vein_context: Option<&'a mut VeinContext<'a>>,
}

/// The surface noise of the columns with the same x in a chunk, which is much faster to sample
/// together.
struct SurfaceNoiseRow {
    x: i32,
    min_z: i32,
    values: [f32; 16],
}

/// How many blocks a [`ThresholdNoise`] samples together, which is much faster. Rules go down a
/// column.
const THRESHOLD_RUN: usize = 16;

struct ThresholdNoise<'a> {
    id: usize,
    sampler: &'a DoublePerlinNoiseSampler,
    /// The column of the last samples, the lowest y of them and how many there are.
    column: i64,
    min_y: i32,
    count: usize,
    values: [f32; THRESHOLD_RUN],
}

impl<'a> ThresholdNoise<'a> {
    const fn new(id: usize, sampler: &'a DoublePerlinNoiseSampler) -> Self {
        Self {
            id,
            sampler,
            column: i64::MIN,
            min_y: 0,
            count: 0,
            values: [0.0; THRESHOLD_RUN],
        }
    }

    /// `column` identifies the column of `x` and `z`.
    fn sample(&mut self, column: i64, x: i32, y: i32, z: i32) -> f32 {
        let is_same_column = self.column == column;
        if is_same_column
            && let Some(&value) = usize::try_from(y - self.min_y)
                .ok()
                .and_then(|index| self.values[..self.count].get(index))
        {
            return value;
        }
        // Many columns only need one block.
        self.count = if is_same_column { THRESHOLD_RUN } else { 1 };
        self.column = column;
        self.min_y = y - (self.count as i32 - 1);
        let values = &mut self.values[..self.count];
        values.fill(0.0);
        let volume = DensityVolume::with_block_step(1, self.count, 1, x, self.min_y, z);
        self.sampler.add_to_volume(values, &volume, 1.0, 1.0, 1.0);
        values[self.count - 1]
    }
}

/// The highest block that can be part of a vein, from `from_y` down.
#[derive(Clone, Copy)]
struct NextVein {
    x: i32,
    z: i32,
    from_y: i32,
    y: i32,
}

with_avx2! {
    /// The highest y that can be part of a vein. `toggles` are those of a column from `min_y` up.
    fn highest_vein(is_iron: bool, min_y: i32, toggles: &[f32]) -> Option<i32> {
        const LANES: usize = 8;
        let is_vein = |i: usize, toggle: f32| {
            VeinContext::vein_input(is_iron, min_y + i as i32, toggle) >= 0.0
        };
        let (rest, chunks) = toggles.as_rchunks::<LANES>();
        for (chunk, toggles) in chunks.iter().enumerate().rev() {
            let first = rest.len() + chunk * LANES;
            let mut any = false;
            for (i, &toggle) in toggles.iter().enumerate() {
                any |= is_vein(first + i, toggle);
            }
            if any {
                return (0..LANES)
                    .rev()
                    .find(|&i| is_vein(first + i, toggles[i]))
                    .map(|i| min_y + (first + i) as i32);
            }
        }
        (0..rest.len())
            .rev()
            .find(|&i| is_vein(i, rest[i]))
            .map(|i| min_y + i as i32)
    }
}

pub struct VeinContext<'a> {
    pub volume: DensityVolume,
    pub vein_toggle: DensityBuffer,
    pub vein_ridged: Option<DensityBuffer>,
    pub router: ChunkVeinRouter<'a>,
    pub ore_random_deriver: &'a XoroshiroSplitter,
    /// For copper and iron.
    next_veins: [Option<NextVein>; 2],
}

impl<'a> VeinContext<'a> {
    #[must_use]
    pub const fn new(
        volume: DensityVolume,
        vein_toggle: DensityBuffer,
        router: ChunkVeinRouter<'a>,
        ore_random_deriver: &'a XoroshiroSplitter,
    ) -> Self {
        Self {
            volume,
            vein_toggle,
            vein_ridged: None,
            router,
            ore_random_deriver,
            next_veins: [None; 2],
        }
    }

    /// Not negative where a vein can be.
    #[inline(always)]
    fn vein_input(is_iron: bool, y: i32, toggle: f32) -> f32 {
        if is_iron {
            if !(-60..-8).contains(&y) {
                return -1.0;
            }
            let closest_to_bound = (-8 - y).min(y - -60) as f32;
            let edge_roundoff = (closest_to_bound.clamp(0.0, 20.0) * 0.01) - 0.2;
            -toggle - 0.4 + edge_roundoff
        } else {
            if !(0..50).contains(&y) {
                return -1.0;
            }
            let closest_to_bound = (50 - y).min(y) as f32;
            let edge_roundoff = (closest_to_bound.clamp(0.0, 20.0) * 0.01) - 0.2;
            toggle - 0.4 + edge_roundoff
        }
    }

    /// The highest y from `y` down to `min_y` that can be part of a vein, or the one below.
    fn next_vein_y(&mut self, is_iron: bool, x: i32, y: i32, z: i32, min_y: i32) -> i32 {
        let known = &mut self.next_veins[usize::from(is_iron)];
        if let Some(next) = known
            && next.x == x
            && next.z == z
            && (next.y..=next.from_y).contains(&y)
        {
            return next.y;
        }
        let bottom = min_y.max(self.volume.min_block_y);
        let top = y.min(self.volume.max_block_y());
        let next_y = self
            .volume
            .index_of_block(x, bottom, z)
            .filter(|_| bottom <= top)
            .and_then(|first| {
                let toggles = &self.vein_toggle[first..=first + (top - bottom) as usize];
                // Below a block of a vein, there usually is another one.
                toggles
                    .last()
                    .is_some_and(|&toggle| Self::vein_input(is_iron, top, toggle) >= 0.0)
                    .then_some(top)
                    .or_else(|| highest_vein(is_iron, bottom, toggles))
            })
            .unwrap_or(min_y - 1);
        *known = Some(NextVein {
            x,
            z,
            from_y: y,
            y: next_y,
        });
        next_y
    }

    pub fn get_density(&mut self, is_iron: bool, x: i32, y: i32, z: i32) -> f32 {
        let Some(index) = self.volume.index_of_block(x, y, z) else {
            return -1.0;
        };
        if Self::vein_input(is_iron, y, self.vein_toggle[index]) < 0.0 {
            return -1.0;
        }
        let vein_ridged = self.vein_ridged.get_or_insert_with(|| {
            let mut ridged = DensityBuffer::acquire(&self.volume);
            self.router.vein_ridged_volume(&mut ridged, &self.volume);
            ridged
        });
        if vein_ridged[index] < 0.0 {
            return -1.0;
        }
        0.7
    }

    #[must_use]
    pub fn get_richness(&self, x: i32, y: i32, z: i32) -> f32 {
        let Some(index) = self.volume.index_of_block(x, y, z) else {
            return 0.0;
        };
        let toggle = self.vein_toggle[index];
        toggle.abs().clamp(0.4, 0.6) - 0.3
    }

    pub fn get_filler_gap(&mut self, x: i32, y: i32, z: i32) -> f32 {
        self.router
            .vein_gap(&puffkin_util::math::vector3::Vector3::new(x, y, z))
    }
}

impl<'a> MaterialRuleContext<'a> {
    #[expect(clippy::too_many_arguments)]
    pub const fn new(
        min_y: i16,
        height: u16,
        random_deriver: &'a XoroshiroSplitter,
        legacy_random_source: bool,
        world_seed: u64,
        terrain_builder: &'a SurfaceTerrainBuilder,
        surface_noise: &'a DoublePerlinNoiseSampler,
        secondary_noise: &'a DoublePerlinNoiseSampler,
        sea_level: i32,
    ) -> Self {
        const HORIZONTAL_POS: i64 = -i64::MAX; // Vanilla
        Self {
            min_y,
            height,
            estimated_surface_heights: [0, 0, 0, 0],
            surface_min_y: 0,
            packed_chunk_pos: i64::MAX,
            unique_horizontal_pos_value: HORIZONTAL_POS - 1, // Because pre increment
            last_unique_horizontal_pos_value: HORIZONTAL_POS - 1,
            last_est_heiht_unique_horizontal_pos_value: HORIZONTAL_POS - 1,
            random_deriver,
            legacy_random_source,
            world_seed,
            terrain_builder,
            fluid_height: 0,
            block_pos_x: 0,
            block_pos_y: 0,
            block_pos_z: 0,
            biome: None,
            surface_biomes: None,
            run_depth: 0,
            secondary_depth: 0.0,
            surface_noise,
            surface_noise_row: SurfaceNoiseRow {
                x: i32::MIN,
                min_z: i32::MIN,
                values: [0.0; 16],
            },
            secondary_noise,
            stone_depth_below: 0,
            stone_depth_above: 0,
            sea_level,
            surface_gradient: (0, 0),
            noise_thresholds: Vec::new(),
            uniform_biomes: None,
            run_bottom: i32::MIN,
            vein_context: None,
        }
    }

    pub fn try_apply_ore_vein(
        &mut self,
        rule: &puffkin_data::material_rule::OreVeinMaterialRule,
    ) -> Option<&'static puffkin_data::BlockState> {
        let block_y = self.block_pos_y;
        if block_y < rule.min_y {
            return None;
        }
        if block_y >= rule.max_y {
            self.limit_run(rule.max_y);
            return None;
        }

        let vein_context = self.vein_context.as_deref_mut()?;
        let next_vein_y = vein_context.next_vein_y(
            rule.is_iron,
            self.block_pos_x,
            block_y,
            self.block_pos_z,
            rule.min_y,
        );
        self.run_bottom = self.run_bottom.max((next_vein_y + 1).min(block_y));
        if next_vein_y < block_y {
            return None;
        }
        let density =
            vein_context.get_density(rule.is_iron, self.block_pos_x, block_y, self.block_pos_z);
        if density <= 0.0 {
            return None;
        }

        let mut random =
            vein_context
                .ore_random_deriver
                .split_pos(self.block_pos_x, block_y, self.block_pos_z);
        if random.next_f32() > density {
            return None;
        }

        let richness = vein_context.get_richness(self.block_pos_x, block_y, self.block_pos_z);
        if random.next_f32() < richness
            && vein_context.get_filler_gap(self.block_pos_x, block_y, self.block_pos_z) < 0.0
        {
            Some(if random.next_f32() < rule.raw_ore_chance {
                rule.raw_ore_block
            } else {
                rule.ore_block
            })
        } else {
            Some(rule.filler_block)
        }
    }

    /// Reports that a result for the current block only holds down to `y`, as long as the blocks
    /// in between are one run of solid ones.
    pub(crate) const fn limit_run(&mut self, y: i32) {
        if y > self.run_bottom {
            self.run_bottom = y;
        }
    }

    /// The biome of the current block and how far down it stays the same, if the biome cells
    /// around it agree.
    fn uniform_biome(&self) -> Option<(u8, i32)> {
        self.uniform_biomes?
            .get(self.block_pos_x, self.block_pos_y, self.block_pos_z)
    }

    fn sample_run_depth(&mut self) -> i32 {
        let min_z = self.block_pos_z & !15;
        let row = &mut self.surface_noise_row;
        if (row.x, row.min_z) != (self.block_pos_x, min_z) {
            (row.x, row.min_z) = (self.block_pos_x, min_z);
            row.values.fill(0.0);
            let volume = DensityVolume::with_block_step(1, 1, 16, row.x, 0, min_z);
            self.surface_noise
                .add_to_volume(&mut row.values, &volume, 1.0, 0.0, 1.0);
        }
        let noise = f64::from(row.values[(self.block_pos_z - min_z) as usize]);
        let rand_val = if self.legacy_random_source {
            use puffkin_util::random::{RandomImpl, hash_block_pos, legacy_rand::LegacyRand};
            let mut root = LegacyRand::from_seed(self.world_seed);
            let factory_seed = root.next_i64() as u64;
            let pos_seed = hash_block_pos(self.block_pos_x, 0, self.block_pos_z) as u64;
            let mut rand = LegacyRand::from_seed(pos_seed ^ factory_seed);
            rand.next_f64()
        } else {
            self.random_deriver
                .split_pos(self.block_pos_x, 0, self.block_pos_z)
                .next_f64()
        };
        (noise * 2.75 + 3.0 + rand_val * 0.25) as i32
    }

    /// `surface_gradient` is how far the terrain rises along x and z.
    pub fn init_horizontal(&mut self, x: i32, z: i32, surface_gradient: (i32, i32)) {
        self.unique_horizontal_pos_value += 1;
        self.block_pos_x = x;
        self.block_pos_z = z;
        self.surface_gradient = surface_gradient;
        self.run_depth = self.sample_run_depth();
    }

    pub const fn init_vertical(
        &mut self,
        stone_depth_above: i32,
        stone_depth_below: i32,
        y: i32,
        fluid_height: i32,
    ) {
        self.block_pos_y = y;
        self.fluid_height = fluid_height;
        self.stone_depth_below = stone_depth_below;
        self.stone_depth_above = stone_depth_above;
        self.biome = None;
    }

    #[expect(
        clippy::panic,
        reason = "surface scheduling guarantees a complete 3x3 biome neighborhood"
    )]
    pub fn get_biome(&mut self, chunk: &ProtoChunk) -> &'a Biome {
        if let Some(biome) = self.biome {
            return biome;
        }
        let biome = if let Some(surface_biomes) = self.surface_biomes {
            if let Some(single_id) = surface_biomes.single_biome() {
                Biome::from_id(single_id).unwrap_or(&Biome::PLAINS)
            } else if let Some((biome_id, _)) = self.uniform_biome() {
                Biome::from_id(biome_id).unwrap_or(&Biome::PLAINS)
            } else {
                let Some(biome_id) = chunk.get_terrain_gen_biome_id_from_neighborhood(
                    surface_biomes,
                    self.block_pos_x,
                    self.block_pos_y,
                    self.block_pos_z,
                ) else {
                    panic!("surface biome neighborhood must cover fuzzy biome lookup");
                };
                Biome::from_id(biome_id).unwrap_or(&Biome::PLAINS)
            }
        } else {
            chunk.get_terrain_gen_biome(self.block_pos_x, self.block_pos_y, self.block_pos_z)
        };
        self.biome = Some(biome);
        biome
    }

    pub fn get_secondary_depth(&mut self) -> f32 {
        if self.last_unique_horizontal_pos_value != self.unique_horizontal_pos_value {
            self.last_unique_horizontal_pos_value = self.unique_horizontal_pos_value;
            self.secondary_depth =
                self.secondary_noise
                    .sample(self.block_pos_x as f64, 0.0, self.block_pos_z as f64);
        }
        self.secondary_depth
    }
}

/// A result that stays the same for all blocks below in a run of solid ones.
const WHOLE_RUN: i32 = i32::MIN;

/// Down a run of solid blocks, the depth below its top grows with every block, the one above its
/// bottom shrinks, and the height of the fluid stays. [`MaterialRuleContext::limit_run`] gets how
/// far down the result holds under these conditions.
pub fn test_condition(
    condition: &MaterialCondition,
    chunk: &mut ProtoChunk,
    context: &mut MaterialRuleContext,
    surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
) -> bool {
    let block_y = context.block_pos_y;
    let (result, holds_down_to) = match condition {
        MaterialCondition::Biome(biome) => {
            let is_biome = BiomeMaterialCondition::test(biome.biome_is, chunk, context);
            let is_single = context
                .surface_biomes
                .is_some_and(|biomes| biomes.single_biome().is_some());
            let bottom = if is_single {
                WHOLE_RUN
            } else {
                context.uniform_biome().map_or(block_y, |(_, y)| y)
            };
            (is_biome, bottom)
        }
        MaterialCondition::NoiseThreshold(noise_threshold) => (
            test_noise_threshold(noise_threshold, context),
            if noise_threshold.is_3d {
                block_y
            } else {
                WHOLE_RUN
            },
        ),
        MaterialCondition::VerticalGradient(vertical_gradient) => {
            test_vertical_gradient(vertical_gradient, context)
        }
        MaterialCondition::YAbove(above_y) => test_above_y_material(above_y, context),
        MaterialCondition::Water(water) => test_water_material(water, context),
        MaterialCondition::Temperature => {
            let biome = context.get_biome(chunk);
            let temperature = biome.weather.compute_temperature(
                context.block_pos_x as f64,
                context.block_pos_y,
                context.block_pos_z as f64,
                context.sea_level,
            );
            (temperature < 0.15f32, block_y)
        }
        MaterialCondition::Steep => (
            context.surface_gradient.0 <= -4 || context.surface_gradient.1 >= 4,
            WHOLE_RUN,
        ),
        MaterialCondition::Not(not) => (
            test_not_material(not, chunk, context, surface_height_estimate_sampler),
            WHOLE_RUN,
        ),
        MaterialCondition::Hole(_hole) => (HoleMaterialCondition::test(context), WHOLE_RUN),
        MaterialCondition::AbovePreliminarySurface(_above) => {
            SurfaceMaterialCondition::test(context, surface_height_estimate_sampler)
        }
        MaterialCondition::StoneDepth(stone_depth) => test_stone_depth(stone_depth, context),
    };
    context.limit_run(holds_down_to);
    result
}

/// Whether `y` reaches `min_y`, and how far down that holds.
const fn at_or_above(y: i32, min_y: i32) -> (bool, i32) {
    if y >= min_y {
        (true, min_y)
    } else {
        (false, WHOLE_RUN)
    }
}

pub struct HoleMaterialCondition;

impl HoleMaterialCondition {
    pub const fn test(context: &MaterialRuleContext) -> bool {
        context.run_depth <= 0
    }
}

const fn test_above_y_material(
    condition: &AboveYMaterialCondition,
    context: &MaterialRuleContext,
) -> (bool, i32) {
    let min_y = condition.anchor.get_y(context.min_y, context.height)
        + context.run_depth * condition.surface_depth_multiplier;
    if condition.add_stone_depth {
        let is_above = context.block_pos_y + context.stone_depth_above >= min_y;
        return (is_above, WHOLE_RUN);
    }
    at_or_above(context.block_pos_y, min_y)
}

pub fn test_not_material(
    condition: &NotMaterialCondition,
    chunk: &mut ProtoChunk,
    context: &mut MaterialRuleContext,
    surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
) -> bool {
    !test_condition(
        condition.invert,
        chunk,
        context,
        surface_height_estimate_sampler,
    )
}

pub struct SurfaceMaterialCondition;

impl SurfaceMaterialCondition {
    fn test(
        context: &mut MaterialRuleContext,
        surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
    ) -> (bool, i32) {
        let surface_y = estimate_surface_height(context, surface_height_estimate_sampler);
        at_or_above(context.block_pos_y, surface_y)
    }
}

pub fn estimate_surface_height(
    context: &mut MaterialRuleContext,
    surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
) -> i32 {
    if context.last_est_heiht_unique_horizontal_pos_value != context.unique_horizontal_pos_value {
        context.last_est_heiht_unique_horizontal_pos_value = context.unique_horizontal_pos_value;
        let x = section_coords::block_to_section(context.block_pos_x);
        let z = section_coords::block_to_section(context.block_pos_z);
        let packed = chunk_pos::packed(x as u64, z as u64) as i64;
        if context.packed_chunk_pos != packed {
            context.packed_chunk_pos = packed;
            context.estimated_surface_heights[0] = surface_height_estimate_sampler.estimate_height(
                section_coords::section_to_block(x),
                section_coords::section_to_block(z),
            );
            context.estimated_surface_heights[1] = surface_height_estimate_sampler.estimate_height(
                section_coords::section_to_block(x + 1),
                section_coords::section_to_block(z),
            );
            context.estimated_surface_heights[2] = surface_height_estimate_sampler.estimate_height(
                section_coords::section_to_block(x),
                section_coords::section_to_block(z + 1),
            );
            context.estimated_surface_heights[3] = surface_height_estimate_sampler.estimate_height(
                section_coords::section_to_block(x + 1),
                section_coords::section_to_block(z + 1),
            );
        }
        let surface = lerp2(
            ((context.block_pos_x & 15) as f32 / 16.0) as f64,
            ((context.block_pos_z & 15) as f32 / 16.0) as f64,
            context.estimated_surface_heights[0] as f64,
            context.estimated_surface_heights[1] as f64,
            context.estimated_surface_heights[2] as f64,
            context.estimated_surface_heights[3] as f64,
        )
        .floor() as i32;
        context.surface_min_y = surface.saturating_add(context.run_depth) - 8;
    }
    context.surface_min_y
}

pub struct BiomeMaterialCondition;

impl BiomeMaterialCondition {
    pub fn test(
        biome_is: &[&'static Biome],
        chunk: &ProtoChunk,
        context: &mut MaterialRuleContext,
    ) -> bool {
        if context.biome.is_none()
            && let Some(surface_biomes) = context.surface_biomes
            && !biome_is.iter().any(|b| surface_biomes.contains_biome(b.id))
        {
            return false;
        }
        let current = context.get_biome(chunk);
        biome_is.contains(&current)
    }
}

pub fn test_noise_threshold(
    condition: &NoiseThresholdMaterialCondition,
    context: &mut MaterialRuleContext,
) -> bool {
    let cached = context
        .noise_thresholds
        .iter()
        .position(|noise| noise.id == condition.noise.id);
    let index = cached.unwrap_or_else(|| {
        let sampler = context
            .terrain_builder
            .threshold_noise(&condition.noise, || {
                DoublePerlinNoiseBuilder::get_noise_sampler(
                    context.random_deriver,
                    context.legacy_random_source,
                    context.world_seed,
                    &condition.noise,
                )
            });
        context
            .noise_thresholds
            .push(ThresholdNoise::new(condition.noise.id, sampler));
        context.noise_thresholds.len() - 1
    });
    let y = if condition.is_3d {
        context.block_pos_y
    } else {
        0
    };
    let value = f64::from(context.noise_thresholds[index].sample(
        context.unique_horizontal_pos_value,
        context.block_pos_x,
        y,
        context.block_pos_z,
    ));
    value >= condition.min_threshold && value <= condition.max_threshold
}

fn test_stone_depth(
    condition: &StoneDepthMaterialCondition,
    context: &mut MaterialRuleContext,
) -> (bool, i32) {
    let depth = if condition.add_surface_depth {
        context.run_depth
    } else {
        0
    };
    let depth_range = if condition.secondary_depth_range == 0 {
        0
    } else {
        let sec = f64::from(context.get_secondary_depth());
        (f64::midpoint(sec, 1.0) * f64::from(condition.secondary_depth_range)) as i32
    };
    let max_depth = 1 + condition.offset + depth + depth_range;
    let block_y = context.block_pos_y;
    match &condition.surface_type {
        VerticalSurfaceType::Ceiling => {
            // How many blocks further down the ceiling is close enough.
            let missing = context.stone_depth_below - max_depth;
            if missing > 0 {
                (false, block_y - missing + 1)
            } else {
                (true, WHOLE_RUN)
            }
        }
        VerticalSurfaceType::Floor => {
            let remaining = max_depth - context.stone_depth_above;
            if remaining >= 0 {
                (true, block_y - remaining)
            } else {
                (false, WHOLE_RUN)
            }
        }
    }
}

const fn test_water_material(
    condition: &WaterMaterialCondition,
    context: &MaterialRuleContext,
) -> (bool, i32) {
    if context.fluid_height == i32::MIN {
        return (true, WHOLE_RUN);
    }
    let min_y = context.fluid_height
        + condition.offset
        + context.run_depth * condition.surface_depth_multiplier;
    if condition.add_stone_depth {
        let is_above = context.block_pos_y + context.stone_depth_above >= min_y;
        return (is_above, WHOLE_RUN);
    }
    at_or_above(context.block_pos_y, min_y)
}

// random_deriver: ThreadLocal<RefCell<LruCache<usize, RandomDeriver>>>,

fn test_vertical_gradient(
    condition: &VerticalGradientMaterialCondition,
    context: &MaterialRuleContext,
) -> (bool, i32) {
    let true_at = condition
        .true_at_and_below
        .get_y(context.min_y, context.height);
    let false_at = condition
        .false_at_and_above
        .get_y(context.min_y, context.height);

    let block_y = context.block_pos_y;
    if block_y <= true_at {
        return (true, WHOLE_RUN);
    }
    if block_y >= false_at {
        return (false, false_at);
    }
    let mapped = puffkin_util::math::map(
        f64::from(block_y),
        f64::from(true_at),
        f64::from(false_at),
        1.0,
        0.0,
    );
    let is_true = if context.legacy_random_source {
        use puffkin_util::random::{RandomImpl, hash_block_pos, legacy_rand::LegacyRand};
        let name_hash = match condition.random_lo {
            13544455532117611141 => 2042456806i32, // minecraft:bedrock_floor
            10285458612719284684 => 343340730i32,  // minecraft:bedrock_roof
            10411719568726253007 => -112689504i32, // minecraft:deepslate
            _ => 0i32,
        };
        let mut root = LegacyRand::from_seed(context.world_seed);
        let root_seed = root.next_i64();
        let mut derived = LegacyRand::from_seed((name_hash as i64 ^ root_seed) as u64);
        let derived_seed = derived.next_i64() as u64;
        let pos_seed = hash_block_pos(context.block_pos_x, block_y, context.block_pos_z) as u64;
        let mut block_rand = LegacyRand::from_seed(pos_seed ^ derived_seed);
        f64::from(block_rand.next_f32()) < mapped
    } else {
        let splitter = context
            .random_deriver
            .from_lo_and_hi(condition.random_lo, condition.random_hi)
            .next_splitter();
        let mut random = splitter.split_pos(context.block_pos_x, block_y, context.block_pos_z);
        f64::from(random.next_f32()) < mapped
    };
    (is_true, block_y)
}

#[cfg(test)]
mod tests {
    use puffkin_util::random::{RandomImpl, legacy_rand::LegacyRand};

    use super::{VeinContext, highest_vein};

    #[test]
    fn highest_vein_is_the_first_one_from_the_top() {
        let mut random = LegacyRand::from_seed(1);
        for len in 0..60 {
            for is_iron in [false, true] {
                let min_y = random.next_bounded_i32(120) - 70;
                let toggles: Vec<f32> = (0..len).map(|_| (random.next_f32() - 0.5) * 1.3).collect();
                let expected = (0..len)
                    .rev()
                    .find(|&i| {
                        VeinContext::vein_input(is_iron, min_y + i, toggles[i as usize]) >= 0.0
                    })
                    .map(|i| min_y + i);
                assert_eq!(highest_vein(is_iron, min_y, &toggles), expected);
            }
        }
    }
}
