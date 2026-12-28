use crate::generation::noise::router::chunk_noise_router::{
    ChunkNoiseFunctionComponent, MutableChunkNoiseFunctionComponentImpl,
};
use crate::generation::noise::router::density_volume::DensityVolume;
pub use puffkin_data::structures::TerrainAdaptation;
use puffkin_util::math::{block_box::BlockBox, vector3::Vector3};
use std::sync::OnceLock;

use super::{NoiseFunctionComponentRange, StaticIndependentChunkNoiseFunctionComponentImpl};

pub const BEARD_KERNEL_RADIUS: i32 = 12;
pub const BEARD_KERNEL_SIZE: i32 = 24;

static BEARD_KERNEL: OnceLock<[f32; 13824]> = OnceLock::new();

#[expect(clippy::large_stack_arrays)]
fn get_beard_kernel() -> &'static [f32; 13824] {
    BEARD_KERNEL.get_or_init(|| {
        let mut kernel = [0.0; 13824];
        for zi in 0..BEARD_KERNEL_SIZE {
            for xi in 0..BEARD_KERNEL_SIZE {
                for yi in 0..BEARD_KERNEL_SIZE {
                    kernel[(zi * 24 * 24 + xi * 24 + yi) as usize] =
                        compute_beard_contribution_kernel(
                            xi - BEARD_KERNEL_RADIUS,
                            yi - BEARD_KERNEL_RADIUS,
                            zi - BEARD_KERNEL_RADIUS,
                        ) as f32;
                }
            }
        }
        kernel
    })
}

fn compute_beard_contribution_kernel(dx: i32, dy: i32, dz: i32) -> f64 {
    compute_beard_contribution(dx, dy as f64 + 0.5, dz)
}

fn compute_beard_contribution(dx: i32, dy: f64, dz: i32) -> f64 {
    let dx = dx as f64;
    let dz = dz as f64;
    let distance_sqr = dx * dx + dy * dy + dz * dz;
    std::f64::consts::E.powf(-distance_sqr / 16.0)
}

fn get_bury_contribution(dx: f32, dy: f32, dz: f32) -> f32 {
    let distance_sq = dx * dx + dy * dy + dz * dz;
    if distance_sq >= 36.0 {
        0.0
    } else {
        1.0 - distance_sq.sqrt() / 6.0
    }
}

fn get_beard_contribution(dx: i32, dy: i32, dz: i32, y_to_ground: i32) -> f32 {
    let xi = dx + BEARD_KERNEL_RADIUS;
    let yi = dy + BEARD_KERNEL_RADIUS;
    let zi = dz + BEARD_KERNEL_RADIUS;

    if is_in_kernel_range(xi) && is_in_kernel_range(yi) && is_in_kernel_range(zi) {
        let dy_with_offset = y_to_ground as f32 + 0.5;
        let distance_sqr =
            (dx as f32) * (dx as f32) + dy_with_offset * dy_with_offset + (dz as f32) * (dz as f32);
        let value = -dy_with_offset
            * (puffkin_util::math::fast_inv_sqrt((distance_sqr / 2.0) as f64) as f32)
            / 2.0;
        let kernel = get_beard_kernel();
        value * kernel[(zi * 24 * 24 + xi * 24 + yi) as usize]
    } else {
        0.0
    }
}

const fn is_in_kernel_range(xi: i32) -> bool {
    xi >= 0 && xi < BEARD_KERNEL_SIZE
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeardifierJunction {
    pub x: i32,
    pub ground_y: i32,
    pub z: i32,
}

impl BeardifierJunction {
    #[inline]
    fn contribution(&self, block_x: i32, block_y: i32, block_z: i32) -> f32 {
        let dy = block_y - self.ground_y;
        get_beard_contribution(block_x - self.x, dy, block_z - self.z, dy) * 0.4
    }

    const fn reach(&self) -> BlockBox {
        let (x, y, z) = (self.x, self.ground_y, self.z);
        BlockBox::new(x, y, z, x, y, z).expand(
            BEARD_KERNEL_RADIUS,
            BEARD_KERNEL_RADIUS,
            BEARD_KERNEL_RADIUS,
        )
    }
}

// Corresponds to Beardifier.Rigid in Java
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeardifierStructure {
    pub bounding_box: BlockBox,
    pub terrain_adaptation: TerrainAdaptation,
    pub ground_level_delta: i32,
}

impl BeardifierStructure {
    const fn ground_y(&self) -> i32 {
        self.bounding_box.min.y + self.ground_level_delta
    }

    #[inline]
    fn contribution(&self, block_x: i32, block_y: i32, block_z: i32) -> f32 {
        let BlockBox { min, max } = self.bounding_box;
        let dx = 0.max((min.x - block_x).max(block_x - max.x));
        let dz = 0.max((min.z - block_z).max(block_z - max.z));
        let dy_to_ground = block_y - self.ground_y();

        match self.terrain_adaptation {
            TerrainAdaptation::None => 0.0,
            TerrainAdaptation::Bury => {
                get_bury_contribution(dx as f32, dy_to_ground as f32 / 2.0, dz as f32)
            }
            TerrainAdaptation::BeardThin => {
                get_beard_contribution(dx, dy_to_ground, dz, dy_to_ground) * 0.8
            }
            TerrainAdaptation::BeardBox => {
                let dy = 0.max((-dy_to_ground).max(block_y - max.y));
                get_beard_contribution(dx, dy, dz, dy_to_ground) * 0.8
            }
            TerrainAdaptation::Encapsulate => {
                let dy = 0.max((min.y - block_y).max(block_y - max.y));
                get_bury_contribution(dx as f32 / 2.0, dy as f32 / 2.0, dz as f32 / 2.0) * 0.8
            }
        }
    }

    /// The contribution is 0 outside of this box.
    fn reach(&self) -> BlockBox {
        let mut reach = self.bounding_box;
        let ground_y = self.ground_y();
        match self.terrain_adaptation {
            TerrainAdaptation::Bury | TerrainAdaptation::BeardThin => {
                (reach.min.y, reach.max.y) = (ground_y, ground_y);
            }
            TerrainAdaptation::BeardBox => {
                reach.min.y = ground_y.min(reach.max.y);
                reach.max.y = ground_y.max(reach.max.y);
            }
            TerrainAdaptation::None | TerrainAdaptation::Encapsulate => {}
        }
        reach.expand(
            BEARD_KERNEL_RADIUS,
            BEARD_KERNEL_RADIUS,
            BEARD_KERNEL_RADIUS,
        )
    }
}

pub type BeardifierRigid = BeardifierStructure;

#[derive(Clone, Debug)]
pub struct Beardifier {
    pub structures: Vec<BeardifierStructure>,
    pub junctions: Vec<BeardifierJunction>,
    pub affected_box: Option<BlockBox>,
}

impl Beardifier {
    pub const EMPTY: Self = Self {
        structures: Vec::new(),
        junctions: Vec::new(),
        affected_box: None,
    };

    #[must_use]
    pub const fn new(
        structures: Vec<BeardifierStructure>,
        junctions: Vec<BeardifierJunction>,
        affected_box: Option<BlockBox>,
    ) -> Self {
        Self {
            structures,
            junctions,
            affected_box,
        }
    }

    #[must_use]
    pub const fn empty() -> Self {
        Self::EMPTY
    }

    /// Whether any block of `volume` can get a contribution.
    #[must_use]
    pub fn affects(&self, volume: &DensityVolume) -> bool {
        self.affected_box.is_some_and(|affected_box| {
            affected_box.min.x <= volume.max_block_x()
                && affected_box.max.x >= volume.min_block_x
                && affected_box.min.y <= volume.max_block_y()
                && affected_box.max.y >= volume.min_block_y
                && affected_box.min.z <= volume.max_block_z()
                && affected_box.max.z >= volume.min_block_z
        })
    }

    #[must_use]
    pub fn sample_value_unchecked(&self, block_x: i32, block_y: i32, block_z: i32) -> f32 {
        let mut noise_value = 0.0;
        for structure in &self.structures {
            noise_value += structure.contribution(block_x, block_y, block_z);
        }
        for junction in &self.junctions {
            noise_value += junction.contribution(block_x, block_y, block_z);
        }
        noise_value
    }
}

impl StaticIndependentChunkNoiseFunctionComponentImpl for Beardifier {
    fn sample(&self, pos: &Vector3<i32>) -> f32 {
        let Some(affected_box) = self.affected_box else {
            return 0.0;
        };

        let block_x = pos.x;
        let block_y = pos.y;
        let block_z = pos.z;

        if !affected_box.contains(block_x, block_y, block_z) {
            return 0.0;
        }

        self.sample_value_unchecked(block_x, block_y, block_z)
    }
}

impl MutableChunkNoiseFunctionComponentImpl for Beardifier {
    fn sample(
        &mut self,
        _component_stack: &mut [ChunkNoiseFunctionComponent],
        pos: &Vector3<i32>,
    ) -> f32 {
        StaticIndependentChunkNoiseFunctionComponentImpl::sample(self, pos)
    }

    fn sample_volume(
        &mut self,
        _component_stack: &mut [ChunkNoiseFunctionComponent],
        buffer: &mut [f32],
        volume: &DensityVolume,
    ) {
        buffer.fill(0.0);
        let Some(affected_box) = self.affected_box.filter(|_| self.affects(volume)) else {
            return;
        };
        let min_x = 0
            .max(affected_box.min.x - volume.min_block_x)
            .div_euclid(volume.step_block_x);
        let min_y = 0
            .max(affected_box.min.y - volume.min_block_y)
            .div_euclid(volume.step_block_y);
        let min_z = 0
            .max(affected_box.min.z - volume.min_block_z)
            .div_euclid(volume.step_block_z);
        let max_x = (volume.size_x as i32 - 1)
            .min((affected_box.max.x - volume.min_block_x).div_euclid(volume.step_block_x));
        let max_y = (volume.size_y as i32 - 1)
            .min((affected_box.max.y - volume.min_block_y).div_euclid(volume.step_block_y));
        let max_z = (volume.size_z as i32 - 1)
            .min((affected_box.max.z - volume.min_block_z).div_euclid(volume.step_block_z));
        let outputs = BlockBox::new(min_x, min_y, min_z, max_x, max_y, max_z);
        // Almost everything is out of reach of any one of them, and adding 0 changes nothing.
        for structure in &self.structures {
            if !matches!(structure.terrain_adaptation, TerrainAdaptation::None) {
                add_in_reach(buffer, volume, &outputs, &structure.reach(), |x, y, z| {
                    structure.contribution(x, y, z)
                });
            }
        }
        for junction in &self.junctions {
            add_in_reach(buffer, volume, &outputs, &junction.reach(), |x, y, z| {
                junction.contribution(x, y, z)
            });
        }
    }
}

/// Adds `contribution` to the outputs of `volume` whose blocks are in `reach`.
#[inline]
fn add_in_reach(
    buffer: &mut [f32],
    volume: &DensityVolume,
    outputs: &BlockBox,
    reach: &BlockBox,
    contribution: impl Fn(i32, i32, i32) -> f32,
) {
    let axis = |first: i32, last: i32, min_block: i32, step: i32, min: i32, max: i32| {
        let min = first.max(-(min_block - min).div_euclid(step));
        let max = last.min((max - min_block).div_euclid(step));
        min.max(0) as usize..(max + 1).max(0) as usize
    };
    let (first, last) = (&outputs.min, &outputs.max);
    let (min, max) = (&reach.min, &reach.max);
    let xs = axis(
        first.x,
        last.x,
        volume.min_block_x,
        volume.step_block_x,
        min.x,
        max.x,
    );
    let ys = axis(
        first.y,
        last.y,
        volume.min_block_y,
        volume.step_block_y,
        min.y,
        max.y,
    );
    let zs = axis(
        first.z,
        last.z,
        volume.min_block_z,
        volume.step_block_z,
        min.z,
        max.z,
    );
    if ys.is_empty() {
        return;
    }
    for z in zs {
        let block_z = volume.block_z(z);
        for x in xs.clone() {
            let block_x = volume.block_x(x);
            let column = volume.index_unchecked(x, 0, z);
            for (value, y) in buffer[column + ys.start..column + ys.end]
                .iter_mut()
                .zip(ys.start..)
            {
                *value += contribution(block_x, volume.block_y(y), block_z);
            }
        }
    }
}

impl NoiseFunctionComponentRange for Beardifier {
    fn min(&self) -> f32 {
        f32::NEG_INFINITY
    }

    fn max(&self) -> f32 {
        f32::INFINITY
    }
}
