use std::cmp::Reverse;

use puffkin_data::{Block, chunk::Biome, tag};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};

use super::{MaterialRuleContext, VeinContext, estimate_surface_height, rule::ChunkMaterialRules};
use crate::{
    biome::cached_chunk_resolver::CachedChunkBiomeResolver,
    chunk::CHUNK_AREA,
    chunk_system::generation_cache::SurfaceBiomeNeighborhood,
    generation::{
        carver::{generate_carving_mask, mask::CarvingMask},
        generator::VanillaGenerator,
        noise::{
            aquifer_sampler::CarverAquiferSampler,
            router::{
                chunk_noise_router::ChunkVeinRouter,
                density_volume::{DensityBuffer, DensityVolume},
                surface_height_sampler::SurfaceHeightEstimateSampler,
            },
        },
        positions::chunk_pos,
        proto_chunk::{ProtoChunk, WAY_BELOW_MIN_Y},
    },
};

/// What to do with the blocks of the noise. Vanilla always paints and carves in one go, but
/// plugins can replace either step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TerrainPass {
    Surface,
    Carvers,
    SurfaceAndCarvers,
}

struct Carving<'a> {
    mask: CarvingMask,
    aquifer: CarverAquiferSampler<'a>,
}

/// How far the terrain rises across a column along x and z.
fn surface_gradient(heights: &[i16; CHUNK_AREA], local_x: i32, local_z: i32) -> (i32, i32) {
    let height = |x: i32, z: i32| {
        i32::from(
            heights[ProtoChunk::local_position_to_height_map_index(x.clamp(0, 15), z.clamp(0, 15))],
        )
    };
    (
        height(local_x + 1, local_z) - height(local_x - 1, local_z),
        height(local_x, local_z + 1) - height(local_x, local_z - 1),
    )
}

impl ProtoChunk {
    /// Vanilla's `ChunkTerrainBuilder.fillChunk`.
    #[expect(clippy::too_many_lines)]
    pub(crate) fn build_terrain(
        &mut self,
        generator: &VanillaGenerator,
        surface_biomes: Option<&SurfaceBiomeNeighborhood>,
        resolver: Option<&CachedChunkBiomeResolver>,
        surface_height_estimate_sampler: &mut SurfaceHeightEstimateSampler,
        pass: TerrainPass,
    ) {
        let start_x = chunk_pos::start_block_x(self.x);
        let start_z = chunk_pos::start_block_z(self.z);
        let min_y = self.bottom_y();

        let settings = generator.settings;
        let random_config = &generator.random_config;
        let terrain_cache = &generator.terrain_cache;

        let paint = pass != TerrainPass::Carvers;
        let mask = (pass != TerrainPass::Surface)
            .then(|| generate_carving_mask(self, generator))
            .flatten();
        let mut carving = mask.map(|mask| Carving {
            mask,
            aquifer: CarverAquiferSampler::new(
                self.x,
                self.z,
                &generator.base_router,
                random_config,
                &settings,
                self.aquifer_sampler.take(),
            ),
        });
        if !paint && carving.is_none() {
            return;
        }

        let mut context = MaterialRuleContext::new(
            self.generation_bottom_y(),
            self.generation_height(),
            &random_config.base_random_deriver,
            random_config.legacy_random_source,
            random_config.seed,
            &terrain_cache.terrain_builder,
            &terrain_cache.surface_noise,
            &terrain_cache.secondary_noise,
            settings.sea_level,
        );
        context.surface_biomes = surface_biomes;
        let uniform_biomes = resolver.map(CachedChunkBiomeResolver::uniform_biomes);
        context.uniform_biomes = uniform_biomes.as_ref();
        let mut vein_context = settings.ore_veins_enabled.then(|| {
            let chunk_min_y = i32::from(min_y);
            let chunk_max_y = chunk_min_y + i32::from(self.height());
            let vein_min_y = (-60).max(chunk_min_y);
            let vein_max_y = 52.min(chunk_max_y);
            let vein_height = (vein_max_y - vein_min_y).max(0) as usize;
            let volume =
                DensityVolume::with_block_step(16, vein_height, 16, start_x, vein_min_y, start_z);
            let mut router = ChunkVeinRouter::generate(&generator.base_router.vein);
            let mut vein_toggle = DensityBuffer::acquire(&volume);
            router.vein_toggle_volume(&mut vein_toggle, &volume);
            VeinContext::new(
                volume,
                vein_toggle,
                router,
                &random_config.ore_random_deriver,
            )
        });
        context.vein_context = vein_context.as_mut();
        let may_contain = |biome: &Biome| {
            paint && surface_biomes.is_none_or(|biomes| biomes.contains_biome(biome.id))
        };
        let extends_surface = [
            Biome::ERODED_BADLANDS,
            Biome::FROZEN_OCEAN,
            Biome::DEEP_FROZEN_OCEAN,
        ]
        .iter()
        .any(may_contain);
        let surface_rules = ChunkMaterialRules::new(generator.surface_rule, surface_biomes);
        // The extensions below change the heights, but not how steep the terrain counts as.
        let heights = self.flat_surface_height_map;

        for local_x in 0..16 {
            for local_z in 0..16 {
                let x = start_x + local_x;
                let z = start_z + local_z;
                let initial_height = self.top_block_height_exclusive(local_x, local_z);
                context.init_horizontal(x, z, surface_gradient(&heights, local_x, local_z));

                let surface_biome = extends_surface.then(|| {
                    context.init_vertical(0, 0, initial_height, i32::MIN);
                    context.get_biome(self)
                });
                if surface_biome == Some(&Biome::ERODED_BADLANDS) {
                    terrain_cache
                        .terrain_builder
                        .place_badlands_pillar(self, x, z, initial_height);
                }

                let mut solid_above_depth = 0;
                // All blocks down to here are solid.
                let mut ceiling = i32::MAX;
                let mut fluid_height = i32::MIN;
                let mut carved_top_block = false;
                // What the surface rules say about the blocks down to a certain y.
                let mut painted = None;
                let mut painted_bottom = i32::MAX;
                let mut next_y = self.top_block_height_exclusive(local_x, local_z);
                while next_y >= i32::from(min_y) {
                    let y = next_y;
                    next_y -= 1;
                    let pos = Vector3::new(x, y, z);
                    let state = self.get_block_state(&pos).to_state();
                    if y < ceiling {
                        let is_carved = || {
                            carving
                                .as_ref()
                                .is_some_and(|c| c.mask.get(local_x as usize, y, local_z as usize))
                        };
                        if state.is_air() {
                            solid_above_depth = 0;
                            fluid_height = i32::MIN;
                            carved_top_block = carved_top_block && is_carved();
                            continue;
                        }
                        if state.is_liquid() {
                            if fluid_height == i32::MIN {
                                fluid_height = y + 1;
                            }
                            carved_top_block = carved_top_block && is_carved();
                            continue;
                        }
                        ceiling = self.ceiling_below(&pos);
                    }

                    solid_above_depth += 1;
                    let solid_below_depth = y - ceiling + 1;
                    if paint {
                        if y < painted_bottom {
                            context.init_vertical(
                                solid_above_depth,
                                solid_below_depth,
                                y,
                                fluid_height,
                            );
                            (painted, painted_bottom) = surface_rules.try_apply(
                                self,
                                &mut context,
                                surface_height_estimate_sampler,
                            );
                            painted_bottom = painted_bottom.max(ceiling).max(i32::from(min_y));
                        }
                        if painted_bottom < y
                            && !carved_top_block
                            && painted.is_none_or(|block| self.keeps_height_maps(block))
                            && !carving.as_ref().is_some_and(|carving| {
                                carving.mask.any_between(
                                    local_x as usize,
                                    local_z as usize,
                                    painted_bottom,
                                    y,
                                )
                            })
                        {
                            if let Some(block) = painted {
                                self.fill_column(x, z, painted_bottom, y, block);
                            }
                            solid_above_depth += y - painted_bottom;
                            next_y = painted_bottom - 1;
                            continue;
                        }
                    }
                    let mut block = painted.unwrap_or(state);
                    let carving = carving
                        .as_mut()
                        .filter(|c| c.mask.get(local_x as usize, y, local_z as usize));

                    if let Some(carving) = carving
                        && !block
                            .id
                            .to_block_id()
                            .has_tag(tag::Block::MINECRAFT_UNCARVABLE)
                        && let (Some(fluid), schedule_fluid_update) = carving
                            .aquifer
                            .compute(&pos, surface_height_estimate_sampler)
                    {
                        carved_top_block |= solid_above_depth == 1;
                        self.set_block_state(x, y, z, fluid);
                        if schedule_fluid_update && fluid.is_liquid() {
                            self.mark_for_post_processing(BlockPos(pos));
                        }
                        continue;
                    }

                    if carved_top_block {
                        // The block below a carved surface becomes the new surface.
                        if block.id.to_block_id() == Block::DIRT {
                            context.init_vertical(1, solid_below_depth, y, fluid_height);
                            let (painted, _) = surface_rules.try_apply(
                                self,
                                &mut context,
                                surface_height_estimate_sampler,
                            );
                            block = painted.unwrap_or(block);
                        }
                        carved_top_block = false;
                    }

                    if block.id != state.id {
                        self.set_block_state(x, y, z, block);
                        if block.is_liquid() {
                            self.mark_for_post_processing(BlockPos(pos));
                        }
                    }
                }

                if let Some(biome) = surface_biome
                    && (biome == &Biome::FROZEN_OCEAN || biome == &Biome::DEEP_FROZEN_OCEAN)
                {
                    let min_surface_level =
                        estimate_surface_height(&mut context, surface_height_estimate_sampler);
                    terrain_cache.terrain_builder.place_iceberg(
                        self,
                        biome,
                        x,
                        z,
                        min_surface_level,
                        initial_height,
                        settings.sea_level,
                        &random_config.base_random_deriver,
                        carving.as_ref().map(|carving| &carving.mask),
                    );
                }
            }
        }
        // Vanilla places the fluids of the noise in the same pass.
        self.post_processing
            .sort_unstable_by_key(|pos| (pos.0.x, pos.0.z, Reverse(pos.0.y)));
    }

    /// Vanilla's `NoiseColumn.getCeilingBelowIndex`.
    fn ceiling_below(&self, pos: &Vector3<i32>) -> i32 {
        let mut solid = self.get_block_state(pos);
        (i32::from(self.bottom_y())..pos.y)
            .rev()
            .find(|&y| {
                let id = self.get_block_state(&Vector3::new(pos.x, y, pos.z));
                if id == solid {
                    return false;
                }
                solid = id;
                let state = id.to_state();
                state.is_air() || state.is_liquid()
            })
            .map_or(WAY_BELOW_MIN_Y, |y| y + 1)
    }
}
