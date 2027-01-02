//! The updates of repeaters in rows, without those that do nothing.
//!
//! When a repeater switches, vanilla updates the shapes of the 6 blocks around it, the block in
//! front of it and the 5 others around that one. In a row of repeaters only the update of the
//! next one does something. This reads all blocks that decide it at once and leaves out what does
//! nothing. Everything else goes the normal way, so the result is always the same.

use std::sync::Arc;

use puffkin_data::{
    Block, BlockDirection, BlockId, BlockState, BlockStateId, HorizontalFacingExt,
    block_properties::HorizontalFacing,
};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::tick::TickPriority;

use puffkin_core::world::World;

use super::{
    abstract_redstone_gate::RedstoneGateBlock,
    redstone_torch::{RTorchProps, RWallTorchProps},
    repeater::{RepeaterBlock, RepeaterProperties},
};

/// Where the blocks are in [`Row::states`]. Those with two are at the sides, clockwise first.
mod at {
    pub const INPUT: usize = 0;
    pub const ABOVE: usize = 1;
    pub const BELOW: usize = 2;
    pub const SIDES: [usize; 2] = [3, 4];
    pub const FAR_SIDES: [usize; 2] = [5, 6];
    pub const FRONT: usize = 7;
    pub const ABOVE_FRONT: usize = 8;
    pub const BELOW_FRONT: usize = 9;
    pub const FRONT_SIDES: [usize; 2] = [10, 11];
    pub const FAR_FRONT_SIDES: [usize; 2] = [12, 13];
    pub const BELOW_FRONT_SIDES: [usize; 2] = [14, 15];
    pub const NEXT: usize = 16;
    pub const BELOW_NEXT: usize = 17;
    pub const NEXT_SIDES: [usize; 2] = [18, 19];
    pub const COUNT: usize = 20;
}

/// The way to each block for a repeater that points north: to the right, up and to the back.
const OFFSETS: [(i32, i32, i32); at::COUNT] = {
    let mut offsets = [(0, 0, 0); at::COUNT];
    offsets[at::INPUT] = (0, 0, 1);
    offsets[at::ABOVE] = (0, 1, 0);
    offsets[at::BELOW] = (0, -1, 0);
    offsets[at::FRONT] = (0, 0, -1);
    offsets[at::ABOVE_FRONT] = (0, 1, -1);
    offsets[at::BELOW_FRONT] = (0, -1, -1);
    offsets[at::NEXT] = (0, 0, -2);
    offsets[at::BELOW_NEXT] = (0, -1, -2);
    let mut side = 0;
    while side < 2 {
        // `facing` looks to the back, so clockwise is to the left.
        let right = if side == 0 { -1 } else { 1 };
        offsets[at::SIDES[side]] = (right, 0, 0);
        offsets[at::FAR_SIDES[side]] = (2 * right, 0, 0);
        offsets[at::FRONT_SIDES[side]] = (right, 0, -1);
        offsets[at::FAR_FRONT_SIDES[side]] = (2 * right, 0, -1);
        offsets[at::BELOW_FRONT_SIDES[side]] = (right, -1, -1);
        offsets[at::NEXT_SIDES[side]] = (right, 0, -2);
        side += 1;
    }
    offsets
};

/// [`OFFSETS`] for a repeater with this `facing`, which is where its power comes from.
const fn turned(facing: HorizontalFacing) -> [Vector3<i32>; at::COUNT] {
    let mut turned = [Vector3::new(0, 0, 0); at::COUNT];
    let mut index = 0;
    while index < at::COUNT {
        let (right, up, back) = OFFSETS[index];
        turned[index] = match facing {
            HorizontalFacing::South => Vector3::new(right, up, back),
            HorizontalFacing::West => Vector3::new(-back, up, right),
            HorizontalFacing::North => Vector3::new(-right, up, -back),
            HorizontalFacing::East => Vector3::new(back, up, -right),
        };
        index += 1;
    }
    turned
}

static SOUTH: [Vector3<i32>; at::COUNT] = turned(HorizontalFacing::South);
static WEST: [Vector3<i32>; at::COUNT] = turned(HorizontalFacing::West);
static NORTH: [Vector3<i32>; at::COUNT] = turned(HorizontalFacing::North);
static EAST: [Vector3<i32>; at::COUNT] = turned(HorizontalFacing::East);

/// A repeater and the blocks around it and the block in front of it.
struct Row<'a> {
    world: &'a Arc<World>,
    states: [BlockStateId; at::COUNT],
    /// Where the repeater gets its power from.
    facing: HorizontalFacing,
    sides: [HorizontalFacing; 2],
}

fn repeater(state: BlockStateId) -> Option<RepeaterProperties> {
    let index = state
        .as_u16()
        .checked_sub(Block::REPEATER.states[0].id.as_u16())?;
    (usize::from(index) < Block::REPEATER.states.len())
        .then(|| RepeaterProperties::from_index(index))
}

/// Whether the diode `state` locks a repeater that has it on `side`. `None` for comparators, whose
/// power is in their block entity.
fn locks(state: BlockStateId, side: HorizontalFacing) -> Option<bool> {
    if let Some(diode) = repeater(state) {
        return Some(diode.powered && diode.facing == side);
    }
    (state.to_block_id().base() != BlockId::COMPARATOR).then_some(false)
}

/// [`locks`] for both sides.
fn is_locked(sides: [(BlockStateId, HorizontalFacing); 2]) -> Option<bool> {
    let [left, right] = sides.map(|(state, side)| locks(state, side));
    Some(left? || right?)
}

fn is_sturdy(floor: BlockStateId) -> bool {
    floor.to_state().is_side_solid(BlockDirection::Up)
}

impl<'a> Row<'a> {
    fn read(world: &'a Arc<World>, pos: BlockPos, facing: HorizontalFacing) -> Self {
        let offsets = match facing {
            HorizontalFacing::South => &SOUTH,
            HorizontalFacing::West => &WEST,
            HorizontalFacing::North => &NORTH,
            HorizontalFacing::East => &EAST,
        };
        Self {
            world,
            states: world.read_blocks(&pos, offsets),
            facing,
            sides: [facing.rotate_clockwise(), facing.rotate_counter_clockwise()],
        }
    }

    /// With the direction each of them is in.
    fn both(&self, sides: [usize; 2]) -> [(BlockStateId, HorizontalFacing); 2] {
        [0, 1].map(|side| (self.states[sides[side]], self.sides[side]))
    }

    /// Whether no update does anything to this block, and it gives no power of its own.
    fn is_plain(&self, state: BlockStateId) -> bool {
        let registry = &self.world.block_registry;
        registry.get_puffkin_block(state.to_block_id()).is_none() && !state.to_state().is_liquid()
    }

    /// Whether `state` powers a repeater that has it as its input, on the side `facing`.
    fn powers(&self, state: BlockStateId, facing: HorizontalFacing) -> Option<bool> {
        if let Some(input) = repeater(state) {
            return Some(input.powered && input.facing == facing);
        }
        match state.to_block_id() {
            BlockId::REDSTONE_TORCH => Some(RTorchProps::from_state_id(state).lit),
            BlockId::REDSTONE_WALL_TORCH => {
                let torch = RWallTorchProps::from_state_id(state);
                Some(torch.lit && torch.facing != facing)
            }
            _ => (self.is_plain(state) && !state.to_state().is_solid_block()).then_some(false),
        }
    }

    /// Whether this is a repeater that points the same way as the row or the other way.
    fn is_parallel(&self, state: BlockStateId) -> bool {
        repeater(state).is_some_and(|other| {
            other.facing == self.facing || other.facing == self.facing.opposite()
        })
    }

    /// Whether the shape updates that come from the repeater change none of the blocks around it.
    fn keeps_shapes(&self) -> bool {
        let is_plain = |index: usize| self.is_plain(self.states[index]);
        let keeps_side = |side: usize| {
            let state = self.states[at::SIDES[side]];
            // The repeater itself can't lock a parallel one, only the block on its other side.
            let far = locks(self.states[at::FAR_SIDES[side]], self.sides[side]);
            self.is_plain(state)
                || self.is_parallel(state)
                    && repeater(state).is_some_and(|other| far == Some(other.locked))
        };
        let input = self.states[at::INPUT];
        // Torches only look at the block that holds them.
        let keeps_input = match input.to_block_id() {
            BlockId::REDSTONE_TORCH => true,
            BlockId::REDSTONE_WALL_TORCH => {
                RWallTorchProps::from_state_id(input).facing != self.facing
            }
            _ => self.is_plain(input) || self.is_parallel(input),
        };
        is_plain(at::ABOVE)
            && is_plain(at::BELOW)
            && keeps_input
            && (is_plain(at::FRONT) || self.is_parallel(self.states[at::FRONT]))
            && [0, 1].into_iter().all(keeps_side)
    }

    /// `DiodeBlock.neighborChanged` of the block in front, with the repeater now `powered`.
    /// Returns false, without having done anything, if that has to go the normal way.
    fn update_front(&self, pos: BlockPos, powered: bool) -> bool {
        let state = self.states[at::FRONT];
        let Some(front) = repeater(state) else {
            return self.is_plain(state);
        };
        if front.facing != self.facing || !is_sturdy(self.states[at::BELOW_FRONT]) {
            return false;
        }
        let next = self.states[at::NEXT];
        let locked = is_locked(self.both(at::FRONT_SIDES));
        let (Some(locked), Some(_)) = (locked, locks(next, self.facing)) else {
            return false;
        };
        if locked
            || front.powered == powered
            || self.world.will_block_tick_this_tick(&pos, &Block::REPEATER)
        {
            return true;
        }
        let points_at_diode =
            repeater(next).is_some_and(|next| next.facing != self.facing.opposite());
        let priority = if points_at_diode {
            TickPriority::ExtremelyHigh
        } else if front.powered {
            TickPriority::VeryHigh
        } else {
            TickPriority::High
        };
        self.world
            .schedule_block_tick(&Block::REPEATER, pos, front.delay * 2, priority);
        true
    }

    /// Whether the update of a block does nothing. `sides` can lock it if it is a repeater, and
    /// `input` powers it.
    fn ignores_update(
        &self,
        pos: BlockPos,
        state: BlockStateId,
        floor: BlockStateId,
        sides: [(BlockStateId, HorizontalFacing); 2],
        input: BlockStateId,
    ) -> bool {
        let Some(other) = repeater(state) else {
            return self.is_plain(state);
        };
        is_sturdy(floor)
            && match is_locked(sides) {
                Some(true) => true,
                Some(false) => self.powers(input, other.facing).is_some_and(|powered| {
                    powered == other.powered
                        || self.world.is_block_tick_scheduled(&pos, &Block::REPEATER)
                }),
                None => false,
            }
    }

    /// Whether the updates of the blocks around the one in front do nothing.
    fn is_front_surrounded_by_unaffected(&self, front_pos: BlockPos) -> bool {
        let front = self.states[at::FRONT];
        let ignores_side = |side: usize| {
            let state = self.states[at::FRONT_SIDES[side]];
            let direction = self.sides[side];
            let Some(other) = repeater(state) else {
                return self.is_plain(state);
            };
            let input = if other.facing == self.facing {
                self.states[at::SIDES[side]]
            } else {
                self.states[at::NEXT_SIDES[side]]
            };
            self.is_parallel(state)
                && self.ignores_update(
                    front_pos.offset(direction.to_offset()),
                    state,
                    self.states[at::BELOW_FRONT_SIDES[side]],
                    [
                        (front, direction.opposite()),
                        (self.states[at::FAR_FRONT_SIDES[side]], direction),
                    ],
                    input,
                )
        };
        let next = self.states[at::NEXT];
        self.is_plain(self.states[at::ABOVE_FRONT])
            && self.is_plain(self.states[at::BELOW_FRONT])
            && repeater(next).is_none_or(|next| next.facing == self.facing)
            && self.ignores_update(
                front_pos.offset(self.facing.opposite().to_offset()),
                next,
                self.states[at::BELOW_NEXT],
                self.both(at::NEXT_SIDES),
                front,
            )
            && [0, 1].into_iter().all(ignores_side)
    }
}

/// The scheduled tick of a repeater. Returns false, without having done anything, if it has to go
/// the normal way.
pub(super) fn tick(
    block: &RepeaterBlock,
    world: &Arc<World>,
    pos: BlockPos,
    state_id: BlockStateId,
) -> bool {
    if world.neighbor_updates_observed() {
        return false;
    }
    let Some(mut props) = repeater(state_id) else {
        return false;
    };
    let row = Row::read(world, pos, props.facing);
    match is_locked(row.both(at::SIDES)) {
        Some(true) => return true,
        Some(false) => {}
        None => return false,
    }
    let input = row.states[at::INPUT];
    let has_power = match row.powers(input, props.facing) {
        Some(powered) => powered,
        None if row.is_plain(input) => {
            block.has_power(world, pos, BlockState::from_id(state_id), &Block::REPEATER)
        }
        None => return false,
    };
    if props.powered && has_power {
        return true;
    }
    if !row.keeps_shapes() {
        return false;
    }

    props.powered = !props.powered;
    if !world.set_block_look(&pos, props.to_state_id(&Block::REPEATER)) {
        return true;
    }
    if props.powered && !has_power {
        world.schedule_block_tick(
            &Block::REPEATER,
            pos,
            props.delay * 2,
            TickPriority::VeryHigh,
        );
    }
    let front_pos = pos.offset(props.facing.opposite().to_offset());
    let is_front_known = row.update_front(front_pos, props.powered);
    if !is_front_known {
        world.update_neighbor(&front_pos, &Block::REPEATER);
    }
    if !is_front_known || !row.is_front_surrounded_by_unaffected(front_pos) {
        world.update_neighbors(&front_pos, Some(props.facing.to_block_direction()));
    }
    true
}

#[cfg(test)]
mod tests {
    use puffkin_core::block::OnScheduledTickArgs;
    use puffkin_util::{
        math::vector2::Vector2,
        random::{RandomImpl, legacy_rand::LegacyRand},
    };
    use puffkin_world::chunk::ChunkData;

    use super::*;
    use crate::test_support::world;

    /// The repeater that ticks is at the corner of four chunks.
    const CENTER: BlockPos = BlockPos::new(0, 64, 0);
    const REACH: i32 = 4;
    const ROUNDS: usize = 1000;

    /// Random rows of repeaters along the x axis with some other blocks in between.
    fn blocks(random: &mut LegacyRand) -> Vec<(BlockPos, BlockStateId)> {
        let others = [
            &Block::AIR,
            &Block::STONE,
            &Block::GLASS,
            &Block::WATER,
            &Block::REDSTONE_WIRE,
            &Block::REDSTONE_TORCH,
            &Block::REDSTONE_BLOCK,
            &Block::REDSTONE_LAMP,
            &Block::COMPARATOR,
            &Block::OBSERVER,
            &Block::PISTON,
        ];
        let any_state = |random: &mut LegacyRand, block: &Block| {
            block.states[random.next_bounded_i32(block.states.len() as i32) as usize].id
        };
        // The more of them there are, the more goes the normal way.
        let others_in_100 = [0, 3, 15][random.next_bounded_i32(3) as usize];
        let turned_in_100 = [2, 20][random.next_bounded_i32(2) as usize];
        let start_of_rows = random.next_bounded_i32(8) - REACH;
        let is_consistent = random.next_bool();
        let mut blocks = Vec::new();
        for z in -REACH..=REACH {
            let reversed = random.next_bounded_i32(4) == 0;
            for x in -REACH..=REACH {
                for y in -1..=1 {
                    let other = random.next_bounded_i32(100) < others_in_100;
                    let state = if other {
                        let block = others[random.next_bounded_i32(others.len() as i32) as usize];
                        any_state(random, block)
                    } else if y == 0 && random.next_bounded_i32(100) < turned_in_100 {
                        any_state(random, &Block::REPEATER)
                    } else if y == 0 && x == start_of_rows {
                        let torch = if random.next_bool() {
                            &Block::REDSTONE_TORCH
                        } else {
                            &Block::REDSTONE_WALL_TORCH
                        };
                        any_state(random, torch)
                    } else if y == 0 {
                        let mut props = RepeaterProperties::default(&Block::REPEATER);
                        props.facing = if reversed {
                            HorizontalFacing::East
                        } else {
                            HorizontalFacing::West
                        };
                        props.delay = random.next_bounded_i32(4) as u8 + 1;
                        // A pulse on its way, or anything.
                        props.powered = if is_consistent {
                            x < 1
                        } else {
                            random.next_bool()
                        };
                        props.to_state_id(&Block::REPEATER)
                    } else if y == -1 {
                        Block::STONE.default_state.id
                    } else {
                        Block::AIR.default_state.id
                    };
                    blocks.push((CENTER.add(x, y, z), state));
                }
            }
        }
        blocks
    }

    /// Repeaters that already wait for a tick.
    fn waiting(random: &mut LegacyRand, blocks: &[(BlockPos, BlockStateId)]) -> Vec<BlockPos> {
        let waiting_in_100 = [0, 50][random.next_bounded_i32(2) as usize];
        blocks
            .iter()
            .filter(|(_, state)| repeater(*state).is_some())
            .map(|(pos, _)| *pos)
            .filter(|pos| *pos != CENTER && random.next_bounded_i32(100) < waiting_in_100)
            .collect()
    }

    /// All blocks and scheduled ticks after the repeater in the center ticked.
    fn result(world: &Arc<World>, blocks: &[(BlockPos, BlockStateId)]) -> Vec<String> {
        let mut result: Vec<_> = blocks
            .iter()
            .map(|(pos, _)| format!("{pos:?} {:?}", world.get_block_state_id(pos)))
            .collect();
        for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
            let ticks = world
                .level
                .read_chunk_sync(&Vector2::new(x, z), |chunk| chunk.block_ticks.to_vec());
            result.extend(ticks.into_iter().flatten().map(|tick| {
                format!(
                    "{} at {:?} in {} with {:?}",
                    tick.value.name, tick.position, tick.delay, tick.priority
                )
            }));
        }
        result
    }

    #[tokio::test]
    async fn the_short_way_does_the_same_as_the_normal_one() {
        let folder = tempfile::tempdir().unwrap();
        let world = world(&folder);
        let place = |blocks: &[(BlockPos, BlockStateId)], waiting: &[BlockPos]| {
            for x in -1..=0 {
                for z in -1..=0 {
                    let chunk = ChunkData::empty_sync(x, z);
                    world.level.loaded_chunks.insert(Vector2::new(x, z), chunk);
                }
            }
            for &(pos, state) in blocks {
                world.write_block_state_if(&pos, state, |_| true);
            }
            for &pos in waiting {
                world.schedule_block_tick(&Block::REPEATER, pos, 1, TickPriority::Normal);
            }
        };
        let mut random = LegacyRand::from_seed(0);
        let mut short = 0;
        for round in 0..ROUNDS {
            let blocks = blocks(&mut random);
            let waiting = waiting(&mut random, &blocks);
            place(&blocks, &waiting);
            let state_id = world.get_block_state_id(&CENTER);
            if repeater(state_id).is_none() {
                continue;
            }
            if !tick(&RepeaterBlock, &world, CENTER, state_id) {
                let unchanged = result(&world, &blocks);
                place(&blocks, &waiting);
                assert_eq!(unchanged, result(&world, &blocks), "round {round}");
                continue;
            }
            short += 1;
            let short_way = result(&world, &blocks);
            place(&blocks, &waiting);
            RepeaterBlock.tick_normally(&OnScheduledTickArgs {
                world: &world,
                block: &Block::REPEATER,
                state_id,
                position: &CENTER,
            });
            assert_eq!(short_way, result(&world, &blocks), "round {round}");
        }
        assert!(short > ROUNDS / 3, "{short} rounds went the short way");
    }
}
