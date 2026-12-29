//! The blocks around an explosion, copied out of their chunks for its rays.

use std::sync::{Arc, LazyLock};

use puffkin_data::{Block, BlockState, BlockStateId};
use puffkin_util::math::{
    boundingbox::BoundingBox, floor_to_i32, position::BlockPos, vector2::Vector2, vector3::Vector3,
};
use puffkin_util::with_avx2;
use puffkin_world::chunk::{ChunkData, palette::BlockPalette};
use puffkin_world::clip::{hits_collision_shape, traverse_blocks};
use rustc_hash::FxHashMap;

use crate::world::World;

/// Rays per axis of the cube whose surface they go through.
const RAYS_PER_AXIS: usize = 16;
/// How many rays an explosion has.
pub(super) const RAYS: usize = RAYS_PER_AXIS.pow(3) - (RAYS_PER_AXIS - 2).pow(3);
/// How far a ray gets in one step.
const STEP: f64 = 0.3f32 as f64;
/// What a ray loses in one step, whatever block it is in.
const STEP_COST: f32 = 0.225_000_01;

/// How many rays go through the blocks at the same time.
const LANES: usize = 8;

/// The x, y and z of a few rays next to each other.
type Lanes = [[f64; LANES]; 3];

/// The steps of all rays, in the order in which they start.
static RAY_STEPS: LazyLock<Box<[Lanes]>> = LazyLock::new(|| {
    const LAST: usize = RAYS_PER_AXIS - 1;
    let direction = |index: usize| f64::from(index as f32 / LAST as f32 * 2.0 - 1.0);
    let mut steps = Vec::with_capacity(RAYS);
    for x in 0..RAYS_PER_AXIS {
        for y in 0..RAYS_PER_AXIS {
            for z in 0..RAYS_PER_AXIS {
                if ![x, y, z].iter().any(|&index| index == 0 || index == LAST) {
                    continue;
                }
                let ray = [direction(x), direction(y), direction(z)];
                let length = (ray[0] * ray[0] + ray[1] * ray[1] + ray[2] * ray[2]).sqrt();
                steps.push(ray.map(|axis| axis / length * STEP));
            }
        }
    }
    let lanes = steps.as_chunks::<LANES>().0.iter();
    lanes
        .map(|rays| std::array::from_fn(|axis| rays.map(|step| step[axis])))
        .collect()
});

/// What a block does to the rays that get into it.
#[derive(Clone, Copy)]
pub(super) struct RayBlock {
    /// What a ray loses to it in each step.
    pub cost: f32,
    /// Whether it still can explode.
    pub can_explode: bool,
}

impl RayBlock {
    /// No ray gets past it, and it does not explode.
    pub const END: Self = Self {
        cost: f32::INFINITY,
        can_explode: false,
    };
}

/// Blocks per axis of the grid for the rays of explosions that do not get further.
const GRID_SIDE: usize = 16;
const GRID_BLOCKS: usize = GRID_SIDE.pow(3);
/// How many steps a ray can take without leaving the grid, which has its center in the middle.
const GRID_STEPS: usize = 24;
/// A ray with more power could take another step. TNT has 5.2 at most.
const GRID_POWER: f32 = 5.3;

with_avx2! {
    /// Finds the blocks of a grid that explode, by y, z and x, in the order in which the rays get to
    /// them. Returns how many there are.
    fn exploded_in_grid(
        center: [f64; 3],
        origin: [f64; 3],
        powers: &[f32; RAYS],
        costs: &[f32; GRID_BLOCKS],
        exploded: &mut [u16; GRID_BLOCKS],
    ) -> usize {
        const ROW: f64 = GRID_SIDE as f64;
        const LAYER: f64 = ROW * ROW;
        /// The bits of a sum with it end with the whole number that was added.
        const WHOLE: f64 = (1u64 << 52) as f64;
        /// A corner, which no ray gets to.
        const NOWHERE: u32 = 0;

        // Guessing wrong at a branch costs more than all the work that could be skipped, so the rays
        // first go to their end without looking at what explodes.
        let start = WHOLE - (origin[0] + origin[1] * LAYER + origin[2] * ROW);
        let mut is_new = [1u8; GRID_BLOCKS];
        is_new[NOWHERE as usize] = 0;
        let mut paths = [[NOWHERE; LANES]; GRID_STEPS];
        let mut count = 0;
        for (steps, power) in RAY_STEPS.iter().zip(powers.as_chunks::<LANES>().0) {
            let mut at = center.map(|axis| [axis; LANES]);
            let mut power = *power;
            let mut len = 0;
            for path in &mut paths {
                let mut block = [0u32; LANES];
                for ray in 0..LANES {
                    let [x, y, z] = [at[0][ray], at[1][ray], at[2][ray]].map(f64::floor);
                    block[ray] = (x + y * LAYER + z * ROW + start).to_bits() as u32;
                }
                for ray in 0..LANES {
                    power[ray] -= costs[block[ray] as usize % GRID_BLOCKS];
                }
                for ray in 0..LANES {
                    path[ray] = if power[ray] > 0.0 { block[ray] } else { NOWHERE };
                }
                let mut goes_on = 0;
                for power in &mut power {
                    *power -= STEP_COST;
                    goes_on |= u32::from(*power > 0.0);
                }
                for (at, steps) in at.iter_mut().zip(steps) {
                    for (at, step) in at.iter_mut().zip(steps) {
                        *at += step;
                    }
                }
                len += 1;
                if goes_on == 0 {
                    break;
                }
            }
            for ray in 0..LANES {
                for path in &paths[..len] {
                    let block = path[ray] as usize % GRID_BLOCKS;
                    exploded[count % GRID_BLOCKS] = block as u16;
                    count += usize::from(is_new[block]);
                    is_new[block] = 0;
                }
            }
        }
        count
    }
}

/// A cube of blocks around the center of an explosion.
struct Cube {
    /// The lowest corner.
    origin: Vector3<i32>,
    side: usize,
    /// By y, z and x.
    states: Vec<BlockStateId>,
    /// Which blocks of each row along x have a collision shape.
    solid: Vec<u64>,
}

impl Cube {
    /// A row has to fit into the bits of a `u64`.
    const MAX_SIDE: i32 = u64::BITS as i32;
    /// Further out than any world border. Every calculation with whole blocks is exact up to here.
    const MAX_COORDINATE: f64 = 1.0e8;

    fn new(center: Vector3<f64>, radius: f64) -> Option<Self> {
        let radius = radius.ceil() as i32;
        let side = radius.saturating_mul(2).saturating_add(1);
        let in_range = |v: f64| v.abs() < Self::MAX_COORDINATE;
        if side > Self::MAX_SIDE
            || !(in_range(center.x) && in_range(center.y) && in_range(center.z))
        {
            return None;
        }
        let side = side as usize;
        Some(Self {
            origin: center.floor_to_i32() - Vector3::new(radius, radius, radius),
            side,
            states: vec![BlockStateId::AIR; side * side * side],
            solid: vec![0; side * side],
        })
    }

    /// Where `position` is from the lowest corner.
    fn offset(&self, position: &BlockPos) -> Option<Vector3<usize>> {
        let offset = |position: i32, origin: i32| {
            let offset = usize::try_from(position.wrapping_sub(origin)).ok()?;
            (offset < self.side).then_some(offset)
        };
        Some(Vector3::new(
            offset(position.0.x, self.origin.x)?,
            offset(position.0.y, self.origin.y)?,
            offset(position.0.z, self.origin.z)?,
        ))
    }

    const fn row(&self, y: usize, z: usize) -> usize {
        y * self.side + z
    }

    /// Where the state of the block at `position` is.
    fn index(&self, position: &BlockPos) -> Option<usize> {
        let offset = self.offset(position)?;
        Some(self.row(offset.y, offset.z) * self.side + offset.x)
    }

    /// The part of a chunk or section that is in the cube, from its first block `min` on: where it
    /// starts in the cube, where it starts in the section, and how many blocks it is long.
    fn overlap(&self, min: i32, origin: i32) -> Option<(usize, usize, usize)> {
        let size = BlockPalette::SIZE as i32;
        let start = min.max(origin);
        let end = (min + size).min(origin + self.side as i32);
        (start < end).then(|| {
            (
                (start - origin) as usize,
                (start - min) as usize,
                (end - start) as usize,
            )
        })
    }

    fn copy_chunk(&mut self, position: Vector2<i32>, min_y: i32, sections: &[BlockPalette]) {
        let size = BlockPalette::SIZE as i32;
        let Some((to_x, from_x, len_x)) = self.overlap(position.x * size, self.origin.x) else {
            return;
        };
        let Some((to_z, from_z, len_z)) = self.overlap(position.y * size, self.origin.z) else {
            return;
        };
        let columns = ((1 << len_x) - 1) << to_x;
        for (index, section) in sections.iter().enumerate() {
            let min_y = min_y + index as i32 * size;
            let Some((to_y, from_y, len_y)) = self.overlap(min_y, self.origin.y) else {
                continue;
            };
            for y in 0..len_y {
                for z in 0..len_z {
                    let row = self.row(to_y + y, to_z + z);
                    let start = row * self.side + to_x;
                    let states = &mut self.states[start..start + len_x];
                    section.copy_row(from_x, from_y + y, from_z + z, states);
                    self.solid[row] = self.solid[row] & !columns | solid_blocks(states) << to_x;
                }
            }
        }
    }

    /// Whether no block in the area has a collision shape. `false` if it is not all in the cube.
    fn is_open(&self, min: &BlockPos, max: &BlockPos) -> bool {
        let (Some(min), Some(max)) = (self.offset(min), self.offset(max)) else {
            return false;
        };
        let columns = (u64::MAX >> (u64::BITS as usize - 1 - (max.x - min.x))) << min.x;
        (min.y..=max.y).all(|y| {
            let rows = self.row(y, min.z)..=self.row(y, max.z);
            self.solid[rows].iter().all(|row| row & columns == 0)
        })
    }
}

/// One bit for each block that has a collision shape.
fn solid_blocks(states: &[BlockStateId]) -> u64 {
    let mut solid = 0;
    let mut last = (BlockStateId::AIR, false);
    for (index, &state) in states.iter().enumerate() {
        if state != last.0 {
            last = (state, !state.to_state().collision_shapes.is_empty());
        }
        solid |= u64::from(last.1) << index;
    }
    solid
}

struct NearChunk {
    chunk: Option<Arc<ChunkData>>,
    /// The version of the blocks in the cube.
    copied: Option<u64>,
}

/// The loaded chunks around an explosion, looked up once. Its rays and exposure checks read blocks
/// through them instead of finding the chunk in the level for every block.
pub(super) struct ExplosionBlocks<'w> {
    world: &'w World,
    min_chunk: Vector2<i32>,
    chunks_per_row: i32,
    chunks: Vec<NearChunk>,
    /// Missing for explosions so large that copying all blocks around them costs too much.
    cube: Option<Cube>,
}

impl<'w> ExplosionBlocks<'w> {
    /// The blocks within `radius` of `center`, and at least those of the grid for its rays.
    pub fn around(world: &'w World, center: Vector3<f64>, radius: f64) -> Self {
        // Whole, like the size of the cube.
        let radius = radius.max(GRID_SIDE as f64 / 2.0).ceil();
        let chunk_at = |x: f64, z: f64| Vector2::new(floor_to_i32(x) >> 4, floor_to_i32(z) >> 4);
        let min = chunk_at(center.x - radius, center.z - radius);
        let max = chunk_at(center.x + radius, center.z + radius);
        let mut chunks = Vec::new();
        for z in min.y..=max.y {
            for x in min.x..=max.x {
                chunks.push(NearChunk {
                    chunk: world.level.read_chunk_sync(&Vector2::new(x, z), Arc::clone),
                    copied: None,
                });
            }
        }
        let mut blocks = Self {
            world,
            min_chunk: min,
            chunks_per_row: max.x - min.x + 1,
            chunks,
            cube: Cube::new(center, radius),
        };
        blocks.refresh();
        blocks
    }

    /// Copies the blocks of chunks again in which one changed. Returns whether that was the case.
    pub fn refresh(&mut self) -> bool {
        let Some(cube) = &mut self.cube else {
            return true;
        };
        let mut changed = false;
        for (index, near) in self.chunks.iter_mut().enumerate() {
            let Some(chunk) = &near.chunk else {
                continue;
            };
            let section = &chunk.section;
            if near.copied == Some(section.block_version.get()) {
                continue;
            }
            changed = true;
            section.with_blocks(|sections| {
                near.copied = Some(section.block_version.get());
                let index = index as i32;
                let (x, z) = (index % self.chunks_per_row, index / self.chunks_per_row);
                cube.copy_chunk(self.min_chunk.add_raw(x, z), section.min_y, sections);
            });
        }
        changed
    }

    /// The block at `position` when its chunk was copied, air outside the build limit and in unloaded
    /// chunks, like `World::get_block_state_id`.
    pub fn state_id(&self, position: &BlockPos) -> BlockStateId {
        self.copied_state_id(position)
            .unwrap_or_else(|| self.read_state_id(position))
    }

    /// Like [`Self::state_id`], but the block that is there now.
    pub fn live_state_id(&self, position: &BlockPos) -> BlockStateId {
        self.near_chunk(position)
            .filter(|near| {
                let chunk = near.chunk.as_ref();
                chunk.is_some_and(|chunk| near.copied == Some(chunk.section.block_version.get()))
            })
            .and_then(|_| self.copied_state_id(position))
            .unwrap_or_else(|| self.read_state_id(position))
    }

    fn copied_state_id(&self, position: &BlockPos) -> Option<BlockStateId> {
        let cube = self.cube.as_ref()?;
        Some(cube.states[cube.index(position)?])
    }

    fn near_chunk(&self, position: &BlockPos) -> Option<&NearChunk> {
        let chunk = position.chunk_position();
        let (x, z) = (chunk.x - self.min_chunk.x, chunk.y - self.min_chunk.y);
        if !(0..self.chunks_per_row).contains(&x) {
            return None;
        }
        self.chunks
            .get(usize::try_from(z * self.chunks_per_row + x).ok()?)
    }

    fn read_state_id(&self, position: &BlockPos) -> BlockStateId {
        if !self.world.is_in_build_limit(*position) {
            return Block::AIR.default_state.id;
        }
        let Some(near) = self.near_chunk(position) else {
            return self.world.get_block_state_id(position);
        };
        let relative = position.chunk_relative_position();
        near.chunk
            .as_ref()
            .and_then(|chunk| {
                chunk.section.get_block_absolute_y(
                    relative.x as usize,
                    position.0.y,
                    relative.z as usize,
                )
            })
            .unwrap_or(Block::AIR.default_state.id)
    }

    /// Whether nothing between two boxes and inside of them has a collision shape. `false` if that
    /// is not known.
    pub fn is_open_between(&self, a: &BoundingBox, b: &BoundingBox) -> bool {
        /// More than a ray through the blocks goes past its ends.
        const MARGIN: f64 = 1.0e-4;
        self.cube.as_ref().is_some_and(|cube| {
            let min = |a: f64, b: f64| a.min(b) - MARGIN;
            let max = |a: f64, b: f64| a.max(b) + MARGIN;
            cube.is_open(
                &BlockPos::floored(
                    min(a.min.x, b.min.x),
                    min(a.min.y, b.min.y),
                    min(a.min.z, b.min.z),
                ),
                &BlockPos::floored(
                    max(a.max.x, b.max.x),
                    max(a.max.y, b.max.y),
                    max(a.max.z, b.max.z),
                ),
            )
        })
    }

    /// Whether a ray hits no collision shape, like a `clip` that misses.
    pub fn is_clear(&self, from: Vector3<f64>, to: Vector3<f64>) -> bool {
        traverse_blocks(from, to, |position| {
            let state = BlockState::from_id(self.state_id(position));
            (!state.collision_shapes.is_empty() && hits_collision_shape(state, position, from, to))
                .then_some(())
        })
        .is_none()
    }

    /// The blocks that explode, air included, in the order in which the rays find them, if each block
    /// that a ray gets into explodes. `None` if a ray may get too far for this.
    ///
    /// `powers` are the ones that the rays start with. `cost` is what a ray loses in each step in a
    /// block. It only gets one of several blocks next to each other with the same state.
    pub fn exploded_nearby(
        &self,
        center: Vector3<f64>,
        powers: &[f32; RAYS],
        cost: impl Fn(&BlockPos) -> f32,
    ) -> Option<Vec<BlockPos>> {
        const HALF: i32 = GRID_SIDE as i32 / 2;
        let cube = self.cube.as_ref()?;
        if powers.iter().any(|&power| power > GRID_POWER) {
            return None;
        }
        let origin = center.floor_to_i32() - Vector3::new(HALF, HALF, HALF);
        let position = |block: usize| {
            BlockPos(origin.add_raw(
                (block % GRID_SIDE) as i32,
                (block / GRID_SIDE / GRID_SIDE) as i32,
                (block / GRID_SIDE % GRID_SIDE) as i32,
            ))
        };

        let mut costs = [f32::INFINITY; GRID_BLOCKS];
        for (row, costs) in costs.as_chunks_mut::<GRID_SIDE>().0.iter_mut().enumerate() {
            let first = position(row * GRID_SIDE);
            let [starts_inside, ends_inside] = [
                first,
                first.offset(Vector3::new(GRID_SIDE as i32 - 1, 0, 0)),
            ]
            .map(|end| self.world.is_in_build_limit(end));
            if starts_inside != ends_inside {
                return None;
            }
            if !starts_inside {
                continue;
            }
            let start = cube.index(&first)?;
            let mut last = None;
            for (x, &state) in cube.states[start..start + GRID_SIDE].iter().enumerate() {
                costs[x] = match last {
                    Some((last, cost)) if last == state => cost,
                    _ => cost(&position(row * GRID_SIDE + x)),
                };
                last = Some((state, costs[x]));
            }
        }

        let mut exploded = [0; GRID_BLOCKS];
        let count = exploded_in_grid(
            [center.x, center.y, center.z],
            [origin.x, origin.y, origin.z].map(f64::from),
            powers,
            &costs,
            &mut exploded,
        );
        let exploded = exploded[..count].iter();
        Some(
            exploded
                .map(|&block| position(usize::from(block)))
                .collect(),
        )
    }
}

/// Like [`ExplosionBlocks::exploded_nearby`], for any explosion. `ray_block` gets each block once, and
/// `explodes` the power that a ray has left in a block, until it says yes.
pub(super) fn exploded_anywhere(
    center: Vector3<f64>,
    powers: &[f32; RAYS],
    ray_block: impl Fn(&BlockPos) -> RayBlock,
    explodes: impl Fn(&BlockPos, f32) -> bool,
) -> Vec<BlockPos> {
    let mut blocks = FxHashMap::<BlockPos, RayBlock>::default();
    let mut positions = Vec::new();
    for (ray, &power) in powers.iter().enumerate() {
        let step = RAY_STEPS[ray / LANES].map(|axis| axis[ray % LANES]);
        let step = Vector3::new(step[0], step[1], step[2]);
        let mut at = center;
        let mut power = power;
        while power > 0.0 {
            let position = BlockPos::floored_v(at);
            let block = blocks
                .entry(position)
                .or_insert_with(|| ray_block(&position));
            // A ray takes several steps through most blocks.
            while power > 0.0 && BlockPos::floored_v(at) == position {
                power -= block.cost;
                if block.can_explode && power > 0.0 && explodes(&position, power) {
                    block.can_explode = false;
                    positions.push(position);
                }
                at += step;
                power -= STEP_COST;
            }
        }
    }
    positions
}
