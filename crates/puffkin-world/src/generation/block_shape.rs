use std::sync::{Mutex, PoisonError};

use puffkin_data::fluid::Fluid;
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId};
use puffkin_util::math::{position::BlockPos, vector3::Axis, vector3::Vector3};
use puffkin_util::random::{RandomGenerator, RandomImpl};

use super::proto_chunk::GenerationCache;
use crate::tick::TickPriority;
use crate::world::{BlockAccessor, ShapeUpdateLevel, WorldPortalExt};

/// Some of the blocks inside of a box, like vanilla's `BitSetDiscreteVoxelShape`.
pub struct BlockShape {
    min: BlockPos,
    size: Vector3<i32>,
    filled: Vec<bool>,
}

impl BlockShape {
    /// An empty shape that has room for `positions`, or `None` without any.
    pub fn around<'a>(positions: impl Iterator<Item = &'a BlockPos> + Clone) -> Option<Self> {
        let min = positions.clone().copied().reduce(BlockPos::min)?;
        let max = positions.copied().reduce(BlockPos::max)?;
        let size = max.0 - min.0 + Vector3::new(1, 1, 1);
        Some(Self {
            min,
            size,
            filled: vec![false; (size.x * size.y * size.z) as usize],
        })
    }

    fn index(&self, pos: BlockPos) -> Option<usize> {
        let local = pos.0 - self.min.0;
        ((0..self.size.x).contains(&local.x)
            && (0..self.size.y).contains(&local.y)
            && (0..self.size.z).contains(&local.z))
        .then(|| ((local.x * self.size.y + local.y) * self.size.z + local.z) as usize)
    }

    #[must_use]
    pub fn is_inside(&self, pos: BlockPos) -> bool {
        self.index(pos).is_some()
    }

    #[must_use]
    pub fn is_filled(&self, pos: BlockPos) -> bool {
        self.index(pos).is_some_and(|index| self.filled[index])
    }

    pub fn fill(&mut self, pos: BlockPos) {
        if let Some(index) = self.index(pos) {
            self.filled[index] = true;
        }
    }

    /// Vanilla `DiscreteVoxelShape.forAllFaces`: every filled block next to one that is not.
    pub fn for_all_faces(&self, mut consume: impl FnMut(BlockPos, BlockDirection)) {
        use BlockDirection::{Down, East, North, South, Up, West};
        for (first, second, along, negative, positive) in [
            (Axis::X, Axis::Y, Axis::Z, North, South),
            (Axis::Z, Axis::X, Axis::Y, Down, Up),
            (Axis::Y, Axis::Z, Axis::X, West, East),
        ] {
            for a in 0..self.size.get_axis(first) {
                for b in 0..self.size.get_axis(second) {
                    let mut previous = None;
                    for c in 0..=self.size.get_axis(along) {
                        let mut local = Vector3::default();
                        local.set_axis(first, a);
                        local.set_axis(second, b);
                        local.set_axis(along, c);
                        let current =
                            Some(BlockPos(self.min.0 + local)).filter(|pos| self.is_filled(*pos));
                        match (previous, current) {
                            (None, Some(pos)) => consume(pos, negative),
                            (Some(pos), None) => consume(pos, positive),
                            _ => {}
                        }
                        previous = current;
                    }
                }
            }
        }
    }
}

/// Vanilla `StructureTemplate.updateShapeAtEdge`: the blocks at the edge of something that was
/// generated and their neighbours outside of it adapt to each other.
pub fn update_shape_at_edge<T: GenerationCache>(
    chunk: &mut T,
    block_registry: &dyn WorldPortalExt,
    shape: &BlockShape,
) {
    shape.for_all_faces(|pos, direction| {
        let neighbor_pos = pos.offset(direction.to_offset());
        let state = GenerationCache::get_block_state(chunk, &pos.0);
        let neighbor = GenerationCache::get_block_state(chunk, &neighbor_pos.0);
        let new_state = update_shape(
            chunk,
            block_registry,
            state,
            pos,
            direction,
            neighbor_pos,
            neighbor,
        );
        if new_state != state {
            chunk.set_block_state(&pos.0, new_state.to_state());
        }
        let new_neighbor = update_shape(
            chunk,
            block_registry,
            neighbor,
            neighbor_pos,
            direction.opposite(),
            pos,
            new_state,
        );
        if new_neighbor != neighbor {
            chunk.set_block_state(&neighbor_pos.0, new_neighbor.to_state());
        }
    });
}

/// Vanilla `Block.updateFromNeighbourShapes`.
pub fn update_from_neighbour_shapes<T: GenerationCache>(
    chunk: &mut T,
    block_registry: &dyn WorldPortalExt,
    mut state: BlockStateId,
    pos: BlockPos,
) -> BlockStateId {
    for direction in BlockDirection::abstract_block_update_order() {
        let neighbor_pos = pos.offset(direction.to_offset());
        let neighbor = GenerationCache::get_block_state(chunk, &neighbor_pos.0);
        state = update_shape(
            chunk,
            block_registry,
            state,
            pos,
            direction,
            neighbor_pos,
            neighbor,
        );
    }
    state
}

fn update_shape<T: GenerationCache>(
    chunk: &mut T,
    block_registry: &dyn WorldPortalExt,
    state: BlockStateId,
    pos: BlockPos,
    direction: BlockDirection,
    neighbor_pos: BlockPos,
    neighbor: BlockStateId,
) -> BlockStateId {
    if state == BlockStateId::AIR {
        return state;
    }
    let random = std::mem::replace(
        chunk.level_random(),
        RandomGenerator::Legacy(puffkin_util::random::legacy_rand::LegacyRand::from_seed(0)),
    );
    let level = GeneratingLevel {
        chunk: &*chunk,
        random: Mutex::new(random),
        ticks: Mutex::new(Vec::new()),
    };
    let state =
        block_registry.update_shape(&level, state, &pos, direction, &neighbor_pos, neighbor);
    let GeneratingLevel { random, ticks, .. } = level;
    *chunk.level_random() = random.into_inner().unwrap_or_else(PoisonError::into_inner);
    for tick in ticks.into_inner().unwrap_or_else(PoisonError::into_inner) {
        match tick {
            NewTick::Block(pos, block, delay, priority) => {
                chunk.schedule_block_tick(pos, block, delay, priority);
            }
            NewTick::Fluid(pos, fluid, delay) => chunk.schedule_fluid_tick(pos, fluid, delay),
        }
    }
    state
}

enum NewTick {
    Block(BlockPos, &'static Block, i32, TickPriority),
    Fluid(BlockPos, &'static Fluid, i32),
}

/// The chunks that are being generated, as a shape update sees them.
struct GeneratingLevel<'a, T> {
    chunk: &'a T,
    random: Mutex<RandomGenerator>,
    ticks: Mutex<Vec<NewTick>>,
}

impl<T> GeneratingLevel<'_, T> {
    fn schedule(&self, tick: NewTick) {
        self.ticks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(tick);
    }
}

impl<T: GenerationCache> BlockAccessor for GeneratingLevel<'_, T> {
    fn get_block(&self, position: &BlockPos) -> &'static Block {
        self.get_block_state_id(position).to_block()
    }

    fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
        self.get_block_state_id(position).to_state()
    }

    fn get_block_state_id(&self, position: &BlockPos) -> BlockStateId {
        GenerationCache::get_block_state(self.chunk, &position.0)
    }

    fn get_block_and_state(&self, position: &BlockPos) -> (&'static Block, &'static BlockState) {
        BlockState::from_id_with_block(self.get_block_state_id(position))
    }
}

impl<T: GenerationCache> ShapeUpdateLevel for GeneratingLevel<'_, T> {
    fn schedule_block_tick(
        &self,
        block: &Block,
        pos: BlockPos,
        delay: i32,
        priority: TickPriority,
    ) {
        let block = Block::from_id(block.id);
        self.schedule(NewTick::Block(pos, block, delay, priority));
    }

    fn schedule_fluid_tick(&self, fluid: &'static Fluid, pos: BlockPos, delay: i32) {
        self.schedule(NewTick::Fluid(pos, fluid, delay));
    }

    fn is_block_tick_scheduled(&self, pos: &BlockPos, block: &Block) -> bool {
        self.chunk.is_block_tick_scheduled(*pos, block)
    }

    fn next_bounded_i32(&self, bound: i32) -> i32 {
        self.random
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .next_bounded_i32(bound)
    }
}
