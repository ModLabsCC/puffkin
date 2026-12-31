//! World borders that hold back water and lava, see [`Worldborder::set_holds_fluids`].
//!
//! [`Worldborder::set_holds_fluids`]: super::border::Worldborder::set_holds_fluids

use std::sync::{Arc, PoisonError};

use puffkin_data::{BlockStateId, fluid::Fluid};
use puffkin_util::math::position::BlockPos;
use puffkin_world::{chunk::ChunkData, chunk_system::ChunkPos, tick::TickPriority};

use super::World;

/// The blocks that a fluid may not leave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidLimits {
    pub min_x: i32,
    pub max_x: i32,
    pub min_z: i32,
    pub max_z: i32,
}

impl FluidLimits {
    #[must_use]
    pub fn contains(&self, x: i32, z: i32) -> bool {
        (self.min_x..=self.max_x).contains(&x) && (self.min_z..=self.max_z).contains(&z)
    }

    /// Whether a fluid can't flow from one block to the next.
    #[must_use]
    pub fn hold_back(&self, from: &BlockPos, to: &BlockPos) -> bool {
        self.contains(from.0.x, from.0.z) && !self.contains(to.0.x, to.0.z)
    }

    const fn grow(&self, blocks: i32) -> Self {
        Self {
            min_x: self.min_x.saturating_sub(blocks),
            max_x: self.max_x.saturating_add(blocks),
            min_z: self.min_z.saturating_sub(blocks),
            max_z: self.max_z.saturating_add(blocks),
        }
    }

    /// Whether the block is outside, with one side to a block that is inside.
    fn is_right_outside(&self, x: i32, z: i32) -> bool {
        let is_corner = |x, z| {
            !(self.min_x..=self.max_x).contains(&x) && !(self.min_z..=self.max_z).contains(&z)
        };
        self.grow(1).contains(x, z) && !self.contains(x, z) && !is_corner(x, z)
    }

    /// Whether the chunk has blocks at the edge, on either side of it.
    fn has_edge_in(&self, chunk: ChunkPos) -> bool {
        let (start_x, start_z) = (chunk.x * 16, chunk.y * 16);
        let (end_x, end_z) = (start_x + 15, start_z + 15);
        let outer = self.grow(1);
        let inner = self.grow(-1);
        let touches = start_x <= outer.max_x
            && end_x >= outer.min_x
            && start_z <= outer.max_z
            && end_z >= outer.min_z;
        touches && !(inner.contains(start_x, start_z) && inner.contains(end_x, end_z))
    }
}

fn is_flowing(state_id: BlockStateId) -> bool {
    let (fluid, state) = Fluid::fluid_state_of(state_id);
    fluid != &Fluid::EMPTY && !state.is_source
}

fn flowing_right_outside(
    chunk: &ChunkData,
    limits: &FluidLimits,
) -> Vec<(BlockPos, &'static Fluid)> {
    let start = BlockPos::new(chunk.x * 16, chunk.section.min_y, chunk.z * 16);
    let columns: Vec<_> = (0..16)
        .flat_map(|x| (0..16).map(move |z| (x, z)))
        .filter(|(x, z)| limits.is_right_outside(start.0.x + x, start.0.z + z))
        .collect();
    let mut flowing = Vec::new();
    if columns.is_empty() {
        return flowing;
    }
    let sections = chunk
        .section
        .block_sections
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    for (index, section) in (0..).zip(&**sections) {
        if !section.contains_matching(is_flowing) {
            continue;
        }
        for (x, z) in &columns {
            for y in 0..16 {
                let state_id = section.get(*x as usize, y as usize, *z as usize);
                if is_flowing(state_id) {
                    let pos = start.add(*x, index * 16 + y, *z);
                    flowing.push((pos, Fluid::of_block_state(state_id)));
                }
            }
        }
    }
    flowing
}

impl World {
    #[must_use]
    pub fn fluid_limits(&self) -> Option<FluidLimits> {
        self.fluid_limits.load()
    }

    /// Whether the border stops a fluid on its way from one block to the next.
    #[must_use]
    pub fn border_holds_back(&self, from: &BlockPos, to: &BlockPos) -> bool {
        (self.fluid_limits.load()).is_some_and(|limits| limits.hold_back(from, to))
    }

    /// Remembers a fluid that the border held back, so that it can flow on once the border moved.
    /// The chunk saves it.
    pub(crate) fn mark_held_fluid(&self, pos: &BlockPos) {
        self.level.read_chunk_sync(&pos.chunk_position(), |chunk| {
            chunk.mark_for_post_processing(*pos);
        });
    }

    /// Follows the border. Fluids only move when something next to them changes, so those at the
    /// edge have to look again.
    pub(super) fn move_fluid_limits(self: &Arc<Self>, limits: Option<FluidLimits>) {
        let before = self.fluid_limits.load();
        if before == limits {
            return;
        }
        self.fluid_limits.store(limits);
        let edges = [before, limits];
        let chunks: Vec<_> = (self.level.loaded_chunks.iter())
            .map(|chunk| *chunk.key())
            .filter(|pos| edges.iter().flatten().any(|edge| edge.has_edge_in(*pos)))
            .collect();
        self.post_process_chunks(&chunks);
        self.dry_fluids_outside(&chunks);
    }

    /// Lets what once flowed over the edge dry up, as nothing feeds it any more.
    pub(super) fn dry_fluids_outside(&self, chunks: &[ChunkPos]) {
        let Some(limits) = self.fluid_limits.load() else {
            return;
        };
        for pos in chunks.iter().filter(|pos| limits.has_edge_in(**pos)) {
            let flowing =
                (self.level).read_chunk_sync(pos, |chunk| flowing_right_outside(chunk, &limits));
            for (pos, fluid) in flowing.into_iter().flatten() {
                let delay = fluid.flow_in(self.dimension.fast_lava).tick_delay;
                self.schedule_fluid_tick(fluid, pos, delay, TickPriority::Normal);
            }
        }
    }
}
