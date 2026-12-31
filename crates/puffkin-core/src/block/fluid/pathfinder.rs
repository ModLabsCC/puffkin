use super::physics;
use crate::block::fluid::flowing_trait::{FlowingFluid, HORIZONTAL_DIRECTIONS};
use crate::world::{World, fluid_border::FluidLimits};
use puffkin_data::{
    BlockDirection, BlockState,
    fluid::{FlowingFluidProperties, Fluid, Level},
};
use puffkin_util::math::position::BlockPos;
use std::sync::Arc;

/// Checks if a position has a hole (downward flow opportunity) below it.
fn is_hole<T: FlowingFluid + ?Sized>(
    fluid_impl: &T,
    world: &Arc<World>,
    fluid: &'static Fluid,
    pos: &BlockPos,
    state: &BlockState,
) -> bool {
    let below_pos = pos.down();
    let below_state = world.get_block_state(&below_pos);
    fluid_impl.is_water_hole(fluid, pos, state, &below_pos, below_state)
}

/// Vanilla `FlowingFluid.getSpread`: where the fluid at `block_pos`, held by `state`, spreads.
///
/// - Holes (downward flow opportunities) get distance 0 priority
/// - All directions with equal minimum distance are returned
/// - One entry per horizontal direction that receives fluid
pub fn get_spread<T: FlowingFluid + Sync + ?Sized>(
    fluid_impl: &T,
    world: &Arc<World>,
    fluid: &'static Fluid,
    block_pos: &BlockPos,
    state: &BlockState,
) -> [Option<(BlockDirection, FlowingFluidProperties)>; 4] {
    let mut min_dist = 1000;
    let mut result = [None; 4];
    let limits = world.fluid_limits();

    for (slot, direction) in HORIZONTAL_DIRECTIONS.into_iter().enumerate() {
        let side_pos = block_pos.offset(direction.to_offset());
        let side_state = world.get_block_state(&side_pos);

        if !fluid_impl
            .can_maybe_pass_through(fluid, block_pos, state, direction, &side_pos, side_state)
        {
            continue;
        }
        if limits.is_some_and(|limits| limits.hold_back(block_pos, &side_pos)) {
            world.mark_held_fluid(block_pos);
            continue;
        }

        // Skip if no valid fluid state for this position
        let Some(new_fluid_props) = fluid_impl.get_new_liquid(world, fluid, &side_pos, side_state)
        else {
            continue;
        };
        if !physics::can_hold_specific_fluid(side_state, fluid, new_fluid_props) {
            continue;
        }

        // Holes get distance 0
        let slope_dist = if is_hole(fluid_impl, world, fluid, &side_pos, side_state) {
            0
        } else {
            get_in_flow_down_distance_iterative(
                fluid_impl,
                world,
                fluid,
                side_pos,
                side_state,
                direction.opposite(),
                limits,
            )
        };

        // Clear results if we find a shorter path
        if slope_dist < min_dist {
            result = [None; 4];
        }

        // Add all directions with equal minimum distance
        if slope_dist <= min_dist {
            if physics::can_be_replaced_with(world, &side_pos, side_state, fluid, direction) {
                result[slot] = Some((direction, new_fluid_props));
            }

            min_dist = slope_dist;
        }
    }
    result
}

/// Largest hole search reach: `getSlopeFindDistance` + 1.
const MAX_REACH: i32 = Fluid::MAX_SLOPE_FIND_DISTANCE as i32 + 1;
/// Grid around the start holding every node within reach.
const GRID: i32 = 2 * MAX_REACH + 1;
const CELLS: usize = (GRID * GRID) as usize;

/// BFS distance to the nearest hole, 1000 if none is within reach.
///
/// Each grid cell is queued at most once, so the queue cannot overflow.
pub fn get_in_flow_down_distance_iterative<T: FlowingFluid + Sync + ?Sized>(
    fluid_impl: &T,
    world: &Arc<World>,
    fluid: &'static Fluid,
    start_pos: BlockPos,
    start_state: &'static BlockState,
    initial_exclude_dir: BlockDirection,
    limits: Option<FluidLimits>,
) -> i32 {
    let reach = fluid_impl.get_max_flow_distance(world);
    let flowing = fluid_impl.get_flowing(Level::L8, true);
    let cell = |pos: BlockPos| {
        ((pos.0.z - start_pos.0.z + MAX_REACH) * GRID + pos.0.x - start_pos.0.x + MAX_REACH)
            as usize
    };

    let mut visited = [false; CELLS];
    // the spreading block itself is never part of a path
    visited[cell(start_pos.offset(initial_exclude_dir.to_offset()))] = true;
    visited[cell(start_pos)] = true;
    let mut queue = [(start_pos, start_state, 0); CELLS];
    queue[0] = (start_pos, start_state, 1);
    let (mut head, mut tail) = (0, 1);

    while head < tail {
        let (pos, state, distance) = queue[head];
        head += 1;

        if is_hole(fluid_impl, world, fluid, &pos, state) {
            return distance;
        }
        if distance == reach {
            continue;
        }

        for direction in HORIZONTAL_DIRECTIONS {
            let next_pos = pos.offset(direction.to_offset());
            if visited[cell(next_pos)]
                || limits.is_some_and(|limits| limits.hold_back(&pos, &next_pos))
            {
                continue;
            }

            // Vanilla `canPassThrough`
            let next_state = world.get_block_state(&next_pos);
            if !fluid_impl
                .can_maybe_pass_through(fluid, &pos, state, direction, &next_pos, next_state)
                || !physics::can_hold_specific_fluid(next_state, fluid, flowing)
            {
                continue;
            }

            visited[cell(next_pos)] = true;
            queue[tail] = (next_pos, next_state, distance + 1);
            tail += 1;
        }
    }

    1000
}
