use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use puffkin_data::noise_router::WrapperType;
use puffkin_util::math::vector3::Vector3;

use crate::generation::biome_coords;

use super::{
    chunk_density_function::{Cache, ChunkSpecificNoiseFunctionComponent},
    chunk_noise_router::ChunkNoiseFunctionComponent,
    density_function::{NoiseFunctionComponentRange, PassThrough},
    proto_noise_router::{
        BEARDIFIER_ZERO_CONSTANT, ProtoNoiseFunctionComponent, ProtoSurfaceEstimator,
    },
};

pub struct SurfaceHeightSamplerBuilderOptions {
    // Minimum y level to check
    minimum_y: i32,
    // Maximum y level to check
    maximum_y: i32,
    y_level_step_count: usize,
}

impl SurfaceHeightSamplerBuilderOptions {
    #[must_use]
    pub const fn new(minimum_y: i32, maximum_y: i32, y_level_step_count: usize) -> Self {
        Self {
            minimum_y,
            maximum_y,
            y_level_step_count,
        }
    }
}

/// The estimates of a generator, which all of its chunks share: neighbours ask for mostly the
/// same columns.
#[derive(Default)]
pub struct SharedEstimates(OnceLock<Box<[AtomicU64]>>);

impl SharedEstimates {
    /// Columns that are this many biome cells close together never replace each other.
    const REGION_BITS: u32 = 6;
    const REGIONS_BITS: u32 = 4;
    const LEN: usize = 1 << (2 * Self::REGION_BITS + Self::REGIONS_BITS);
    const COORDINATE_BITS: u32 = 24;

    fn slot(&self, cell_x: i32, cell_z: i32) -> &AtomicU64 {
        let estimates = self.0.get_or_init(|| {
            // SAFETY: zeroes are a valid value. The system gives out such memory page by page.
            unsafe { Box::new_zeroed_slice(Self::LEN).assume_init() }
        });
        let region = (cell_x >> Self::REGION_BITS)
            .wrapping_mul(5)
            .wrapping_add(cell_z >> Self::REGION_BITS) as usize;
        let mask = (1 << Self::REGION_BITS) - 1;
        let in_region = ((cell_x & mask) << Self::REGION_BITS | (cell_z & mask)) as usize;
        &estimates[(region << (2 * Self::REGION_BITS) | in_region) % Self::LEN]
    }

    /// The column in the upper bits. An estimate is never `i16::MIN`, so no entry is 0.
    fn entry(cell_x: i32, cell_z: i32) -> u64 {
        let coordinate = |cell: i32| u64::from(cell as u32) & ((1 << Self::COORDINATE_BITS) - 1);
        (coordinate(cell_x) << Self::COORDINATE_BITS | coordinate(cell_z)) << i16::BITS
    }

    fn get_or_insert_with(&self, cell_x: i32, cell_z: i32, estimate: impl FnOnce() -> i32) -> i32 {
        let slot = self.slot(cell_x, cell_z);
        let column = Self::entry(cell_x, cell_z);
        let known = slot.load(Relaxed);
        if known != 0 && known >> i16::BITS == column >> i16::BITS {
            return i32::from((known as u16 ^ 0x8000) as i16);
        }
        let estimate = estimate();
        if let Ok(short) = i16::try_from(estimate)
            && short != i16::MIN
        {
            slot.store(column | u64::from(short as u16 ^ 0x8000), Relaxed);
        }
        estimate
    }
}

pub struct SurfaceHeightEstimateSampler<'a> {
    minimum_y: i32,
    maximum_y: i32,
    y_level_step_count: usize,

    base: &'a ProtoSurfaceEstimator,
    component_stack: Option<Box<[ChunkNoiseFunctionComponent<'a>]>>,
}

impl<'a> SurfaceHeightEstimateSampler<'a> {
    pub fn estimate_height(&mut self, block_x: i32, block_z: i32) -> i32 {
        let cell_x = biome_coords::from_block(block_x);
        let cell_z = biome_coords::from_block(block_z);
        let base = self.base;
        base.estimates.get_or_insert_with(cell_x, cell_z, || {
            self.calculate_height_estimate(
                biome_coords::to_block(cell_x),
                biome_coords::to_block(cell_z),
            )
        })
    }

    fn calculate_height_estimate(&mut self, aligned_x: i32, aligned_z: i32) -> i32 {
        let pos = Vector3::new(aligned_x, 0, aligned_z);
        let base = self.base;
        let component_stack = self
            .component_stack
            .get_or_insert_with(|| Self::build_component_stack(base));

        // If the top-most component is FindTopSurface, we want to perform a precise search
        // rather than the coarse cell-stepping search it does internally.
        if let Some(ChunkNoiseFunctionComponent::Dependent(
            crate::generation::noise::router::proto_noise_router::DependentProtoNoiseFunctionComponent::FindTopSurface(fts),
        )) = component_stack.last()
        {
            let upper_bound_index = fts.upper_bound_index();
            let density_index = fts.density_index();
            let cell_height = fts.cell_height();
            let upper = ChunkNoiseFunctionComponent::sample_from_stack(
                &mut component_stack[..=upper_bound_index],
                &pos,
            );

            // First find the coarse cell that contains the surface
            let mut y = (upper / cell_height as f32).floor() as i32 * cell_height;
            while y >= self.minimum_y {
                let density = ChunkNoiseFunctionComponent::sample_from_stack(
                    &mut component_stack[..=density_index],
                    &Vector3::new(aligned_x, y, aligned_z),
                );
                if density > 0.0 {
                    return y;
                }
                y -= cell_height;
            }

            return self.minimum_y;
        }

        let surface_y = ChunkNoiseFunctionComponent::sample_from_stack(component_stack, &pos);
        surface_y.floor() as i32
    }

    #[must_use]
    pub const fn generate(
        base: &'a ProtoSurfaceEstimator,
        build_options: &SurfaceHeightSamplerBuilderOptions,
    ) -> Self {
        Self {
            base,
            component_stack: None,

            maximum_y: build_options.maximum_y,
            minimum_y: build_options.minimum_y,
            y_level_step_count: build_options.y_level_step_count,
        }
    }

    fn build_component_stack(
        base: &'a ProtoSurfaceEstimator,
    ) -> Box<[ChunkNoiseFunctionComponent<'a>]> {
        let mut component_stack =
            Vec::<ChunkNoiseFunctionComponent>::with_capacity(base.full_component_stack.len());
        for base_component in &base.full_component_stack {
            let chunk_component = match base_component {
                ProtoNoiseFunctionComponent::Dependent(dependent) => {
                    ChunkNoiseFunctionComponent::Dependent(dependent)
                }
                ProtoNoiseFunctionComponent::Independent(independent) => {
                    ChunkNoiseFunctionComponent::Independent(independent)
                }
                ProtoNoiseFunctionComponent::PassThrough(pass_through) => {
                    ChunkNoiseFunctionComponent::PassThrough(pass_through.clone())
                }
                ProtoNoiseFunctionComponent::Beardifier(_) => {
                    ChunkNoiseFunctionComponent::Independent(&BEARDIFIER_ZERO_CONSTANT)
                }
                ProtoNoiseFunctionComponent::Wrapper(wrapper) => {
                    //NOTE: Due to our previous invariant with the proto-function, it is guaranteed
                    // that the wrapped function is already on the stack
                    let min_value = component_stack[wrapper.input_index].min();
                    let max_value = component_stack[wrapper.input_index].max();

                    match wrapper.wrapper_type {
                        WrapperType::Cache => ChunkNoiseFunctionComponent::Chunk(
                            ChunkSpecificNoiseFunctionComponent::Cache(Cache::new(
                                wrapper.input_index,
                                min_value,
                                max_value,
                            )),
                        ),
                        WrapperType::Interpolated { .. } => {
                            ChunkNoiseFunctionComponent::PassThrough(PassThrough::new(
                                wrapper.input_index,
                                min_value,
                                max_value,
                            ))
                        }
                    }
                }
            };
            component_stack.push(chunk_component);
        }

        component_stack.into_boxed_slice()
    }
}
