use super::{pathfinder, physics, place_source_water};
use crate::world::World;
pub use puffkin_data::fluid::FlowingFluidProperties;
use puffkin_data::{
    Block, BlockDirection, BlockState, BlockStateId,
    fluid::{Falling, Fluid, FluidFlow, Level},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub(super) const HORIZONTAL_DIRECTIONS: [BlockDirection; 4] = [
    BlockDirection::North,
    BlockDirection::South,
    BlockDirection::West,
    BlockDirection::East,
];

#[allow(async_fn_in_trait)]
pub trait FlowingFluid: Send + Sync {
    /// Flowing fluid of this family.
    fn fluid(&self) -> &'static Fluid;

    fn flow(&self, world: &World) -> FluidFlow {
        self.fluid().flow_in(world.dimension.fast_lava)
    }

    fn get_level_decrease_per_block(&self, world: &World) -> i32 {
        self.flow(world).drop_off.into()
    }

    fn get_flow_speed(&self, world: &World) -> u8 {
        self.flow(world).tick_delay
    }

    fn get_source(&self, falling: bool) -> FlowingFluidProperties {
        self.get_flowing(Level::L8, falling)
    }

    fn get_flowing(&self, level: Level, falling: bool) -> FlowingFluidProperties {
        FlowingFluidProperties {
            level,
            falling: if falling {
                Falling::True
            } else {
                Falling::False
            },
        }
    }

    /// Hole search reach: vanilla finds holes up to `getSlopeFindDistance` + 1 blocks away.
    fn get_max_flow_distance(&self, world: &World) -> i32 {
        i32::from(self.flow(world).slope_find_distance) + 1
    }

    fn can_convert_to_source(&self, world: &Arc<World>) -> bool;

    /// Runs before a spreading fluid breaks a block.
    fn before_destroying_block(&self, _world: &Arc<World>, _pos: &BlockPos) {}

    /// Returns whether the block state contains the given fluid.
    fn has_fluid_at(&self, fluid: &'static Fluid, state_id: BlockStateId) -> bool {
        self.get_effective_props(fluid, state_id).is_some()
    }

    /// Vanilla `isSourceBlockOfThisType`.
    fn is_source_at(&self, fluid: &'static Fluid, state_id: BlockStateId) -> bool {
        self.get_effective_props(fluid, state_id)
            .is_some_and(FlowingFluidProperties::is_source)
    }

    /// Preserves flowing levels and treats water inside other blocks as source water.
    fn get_effective_props(
        &self,
        fluid: &'static Fluid,
        state_id: BlockStateId,
    ) -> Option<FlowingFluidProperties> {
        if let Some(props) = FlowingFluidProperties::from_state_id(state_id, fluid) {
            return Some(props);
        }
        if fluid.matches_type(&Fluid::WATER) && Fluid::of_block_state(state_id).matches_type(fluid)
        {
            return Some(self.get_source(false));
        }
        None
    }

    /// The random draw of vanilla's `getSpreadDelay`. The delay itself has no effect: placing the
    /// new level already schedules the next tick, and vanilla drops the second one.
    fn roll_spread_delay(
        &self,
        _world: &World,
        _pos: &BlockPos,
        _old_props: FlowingFluidProperties,
        _new_props: FlowingFluidProperties,
    ) {
    }

    /// Vanilla `FlowingFluid.tick`: updates a flowing fluid's level from its neighbors, then
    /// spreads. Sources always spread without state changes.
    fn on_scheduled_tick_internal(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
    ) {
        let mut state = world.get_block_state(block_pos);
        let Some(mut props) = self.get_effective_props(fluid, state.id) else {
            return;
        };

        if !props.is_source() {
            let Some(new_props) = self.get_new_liquid(world, fluid, block_pos, state) else {
                world.set_block_state(
                    block_pos,
                    Block::AIR.default_state.id,
                    BlockFlags::NOTIFY_ALL,
                );
                return; // Don't spread if fluid is gone
            };
            self.roll_spread_delay(world, block_pos, props, new_props);
            // Block levels above 8 are the same falling fluid as level 8.
            if new_props != props {
                state = new_props.to_state_id(fluid).to_state();
                props = new_props;
                // Placing the new level schedules the next tick.
                world.set_block_state(block_pos, state.id, BlockFlags::NOTIFY_ALL);
            }
        }

        self.spread(world, fluid, block_pos, state, props);
    }

    /// Vanilla `FlowingFluid.spread`: down if the fluid fits there, else to the sides.
    fn spread(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        state: &BlockState,
        props: FlowingFluidProperties,
    ) {
        let below_state = world.get_block_state(&block_pos.down());
        let new_below = self.get_new_below(world, fluid, block_pos, state, below_state);
        if let Some(new_below) = new_below {
            self.spread_to(world, fluid, block_pos, BlockDirection::Down, new_below);
        }
        let falls = new_below.is_some();
        if self.flows_to_sides(world, fluid, block_pos, state, props, below_state, falls) {
            for (direction, props) in self.get_side_spread(world, fluid, block_pos, state, props) {
                self.spread_to(world, fluid, block_pos, direction, props);
            }
        }
    }

    /// What the block below gets from the fluid at `block_pos`, if it falls.
    fn get_new_below(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        state: &BlockState,
        below_state: &BlockState,
    ) -> Option<FlowingFluidProperties> {
        let down = BlockDirection::Down;
        let below_pos = block_pos.down();
        if !self.can_maybe_pass_through(fluid, block_pos, state, down, &below_pos, below_state) {
            return None;
        }
        let new_below = self.get_new_liquid(world, fluid, &below_pos, below_state)?;
        (physics::can_be_replaced_with(world, &below_pos, below_state, fluid, down)
            && physics::can_hold_specific_fluid(below_state, fluid, new_below))
        .then_some(new_below)
    }

    /// Whether the fluid at `block_pos` spreads to the sides. `falls` is whether it does downwards.
    #[expect(clippy::too_many_arguments)]
    fn flows_to_sides(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        state: &BlockState,
        props: FlowingFluidProperties,
        below_state: &BlockState,
        falls: bool,
    ) -> bool {
        if falls {
            return self.count_source_neighbors(world, fluid, block_pos) >= 3;
        }
        props.is_source()
            || !self.is_water_hole(fluid, block_pos, state, &block_pos.down(), below_state)
    }

    /// What the block in `direction` gets if the fluid at `block_pos` spreads now. Nothing if that
    /// fluid is about to drain.
    fn get_spread_toward(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        direction: BlockDirection,
    ) -> Option<FlowingFluidProperties> {
        let state = world.get_block_state(block_pos);
        let props = self.get_effective_props(fluid, state.id)?;
        if !props.is_source() {
            self.get_new_liquid(world, fluid, block_pos, state)?;
        }
        let below_state = world.get_block_state(&block_pos.down());
        let new_below = self.get_new_below(world, fluid, block_pos, state, below_state);
        if direction == BlockDirection::Down {
            return new_below;
        }
        let falls = new_below.is_some();
        if !self.flows_to_sides(world, fluid, block_pos, state, props, below_state, falls) {
            return None;
        }
        self.get_side_spread(world, fluid, block_pos, state, props)
            .find_map(|(side, props)| (side == direction).then_some(props))
    }

    /// Vanilla `FlowingFluid.canMaybePassThrough`. Doesn't check which fluid the target takes.
    fn can_maybe_pass_through(
        &self,
        fluid: &'static Fluid,
        source_pos: &BlockPos,
        source_state: &BlockState,
        direction: BlockDirection,
        target_pos: &BlockPos,
        target_state: &BlockState,
    ) -> bool {
        !self.is_source_at(fluid, target_state.id)
            && physics::can_hold_any_fluid(target_state.id.to_block())
            && physics::can_pass_through_wall(
                direction,
                source_pos,
                source_state,
                target_pos,
                target_state,
            )
    }

    /// Vanilla `FlowingFluid.isWaterHole`: the fluid at `top_pos` can fall, or already does.
    fn is_water_hole(
        &self,
        fluid: &'static Fluid,
        top_pos: &BlockPos,
        top_state: &BlockState,
        bottom_pos: &BlockPos,
        bottom_state: &BlockState,
    ) -> bool {
        (self.has_fluid_at(fluid, bottom_state.id)
            || physics::can_hold_any_fluid(bottom_state.id.to_block())
                && physics::can_hold_specific_fluid(
                    bottom_state,
                    fluid,
                    self.get_flowing(Level::L8, true),
                ))
            && physics::can_pass_through_wall(
                BlockDirection::Down,
                top_pos,
                top_state,
                bottom_pos,
                bottom_state,
            )
    }

    /// Vanilla `sourceNeighborCount`.
    fn count_source_neighbors(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
    ) -> usize {
        HORIZONTAL_DIRECTIONS
            .into_iter()
            .filter(|direction| {
                let neighbor_pos = block_pos.offset(direction.to_offset());
                self.is_source_at(fluid, world.get_block_state_id(&neighbor_pos))
            })
            .count()
    }

    /// Vanilla `FlowingFluid.getNewLiquid`: the fluid `block_pos`, holding `state`, gets from its
    /// neighbors, or `None` if it drains.
    ///
    /// Priority order:
    /// 1. Source formation (2+ adjacent sources + solid/source below)
    /// 2. Fluid above forces falling state (level 8, falling)
    /// 3. Highest neighbor minus dropoff
    fn get_new_liquid(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        state: &BlockState,
    ) -> Option<FlowingFluidProperties> {
        let mut highest_neighbor = 0;
        let mut neighbor_source_count = 0;
        let limits = world.fluid_limits();
        for direction in HORIZONTAL_DIRECTIONS {
            let neighbor_pos = block_pos.offset(direction.to_offset());
            let neighbor_state = world.get_block_state(&neighbor_pos);
            let Some(neighbor_props) = self.get_effective_props(fluid, neighbor_state.id) else {
                continue;
            };
            if limits.is_some_and(|limits| limits.hold_back(&neighbor_pos, block_pos)) {
                continue;
            }
            if !physics::can_pass_through_wall(
                direction,
                block_pos,
                state,
                &neighbor_pos,
                neighbor_state,
            ) {
                continue;
            }

            if neighbor_props.is_source() {
                neighbor_source_count += 1;
            }

            // Falling water from the side counts as level 8
            let neighbor_level = if neighbor_props.falling == Falling::True {
                8
            } else {
                i32::from(neighbor_props.level.to_index()) + 1
            };
            highest_neighbor = highest_neighbor.max(neighbor_level);
        }

        if neighbor_source_count >= 2 && self.can_convert_to_source(world) {
            let below_state = world.get_block_state(&block_pos.down());
            if below_state.is_solid() || self.is_source_at(fluid, below_state.id) {
                return Some(self.get_source(false));
            }
        }

        let above_pos = block_pos.up();
        let above_state = world.get_block_state(&above_pos);
        if self.has_fluid_at(fluid, above_state.id)
            && physics::can_pass_through_wall(
                BlockDirection::Up,
                block_pos,
                state,
                &above_pos,
                above_state,
            )
        {
            return Some(self.get_flowing(Level::L8, true));
        }

        let drop_off = self.get_level_decrease_per_block(world);
        Level::from_amount(highest_neighbor - drop_off).map(|level| self.get_flowing(level, false))
    }

    /// Vanilla `FlowingFluid.spreadTo`: fills a block that holds liquids, or breaks the block in
    /// the way and places the fluid.
    ///
    /// Called by `spread_to` implementations after fluid-specific pre-checks.
    fn apply_spread(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        from_pos: &BlockPos,
        direction: BlockDirection,
        new_props: FlowingFluidProperties,
    ) {
        let pos = &from_pos.offset(direction.to_offset());
        let replaced_state = world.get_block_state(pos);
        let replaced = replaced_state.id.to_block();
        let state_id = new_props.to_state_id(fluid);
        // Before the replaced block breaks, so a cancel leaves it in place.
        let event = crate::plugin::api::events::block::block_from_to::BlockFromToEvent::new(
            world.clone(),
            *from_pos,
            *pos,
            Block::from_state_id(state_id),
        );
        if world.fire_block_event(pos, replaced, event).is_none() {
            return;
        }

        if physics::is_liquid_block_container(replaced) {
            place_source_water(world, pos, replaced_state);
            return;
        }
        if !replaced_state.is_air() {
            self.before_destroying_block(world, pos);
            world.break_block(pos, None, BlockFlags::NOTIFY_ALL);
        }
        // Placing the fluid schedules its tick.
        world.set_block_state(pos, state_id, BlockFlags::NOTIFY_ALL);
    }

    /// Spreads fluid from a position to its neighbor in `direction`.
    ///
    /// Default implementation delegates to `apply_spread`. Implementations like
    /// lava can override to add fluid-specific logic (e.g., water -> stone conversion).
    fn spread_to(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        from_pos: &BlockPos,
        direction: BlockDirection,
        props: FlowingFluidProperties,
    ) {
        self.apply_spread(world, fluid, from_pos, direction, props);
    }

    /// Where vanilla `FlowingFluid.spreadToSides` spreads the fluid.
    ///
    /// Uses `get_spread` to find optimal flow directions (shortest distance to holes)
    /// and the computed fluid state for each target position.
    fn get_side_spread(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        state: &BlockState,
        props: FlowingFluidProperties,
    ) -> impl Iterator<Item = (BlockDirection, FlowingFluidProperties)> {
        let drop_off = self.get_level_decrease_per_block(world);
        let current_level = i32::from(props.level.to_index()) + 1;
        let effective_level = if props.falling == Falling::True {
            7
        } else {
            current_level - drop_off
        };

        let spread = if effective_level > 0 {
            pathfinder::get_spread(self, world, fluid, block_pos, state)
        } else {
            [None; 4]
        };
        spread.into_iter().flatten()
    }
}
