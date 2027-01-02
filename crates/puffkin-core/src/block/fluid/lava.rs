use super::flowing_trait::{FlowingFluid, HORIZONTAL_DIRECTIONS};
use super::form_from_fluid;
use crate::block::common::fire;
use crate::{
    block::{FluidMetadata, fluid::FluidBehaviour},
    entity::{
        EntityBase,
        block_effects::{InsideBlockEffectType, InsideBlockEffects},
    },
    world::World,
};
use puffkin_data::fluid::{Falling, FlowingFluidProperties};
use puffkin_data::{
    Block, BlockDirection, BlockState,
    fluid::Fluid,
    tag::{self, Taggable},
    world::WorldEvent,
};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::{vector2::Vector2, vector3::Vector3};
use puffkin_world::{tick::TickPriority, world::BlockFlags};
use std::{iter, sync::Arc};

pub struct FlowingLava;

impl FluidMetadata for FlowingLava {
    fn ids() -> Box<[u16]> {
        [Fluid::LAVA.id].into()
    }
}

impl FlowingLava {
    fn can_spread_fire_around(world: &Arc<World>, pos: &BlockPos) -> bool {
        let spread_radius = world
            .level_info
            .load()
            .game_rules
            .fire_spread_radius_around_player;

        if spread_radius == -1 {
            return true;
        }
        if spread_radius <= 0 {
            return false;
        }

        let target = Vector3::new(f64::from(pos.0.x), f64::from(pos.0.y), f64::from(pos.0.z));
        let max_distance_sq = (spread_radius as f64).powi(2);
        world.players.load().iter().any(|player| {
            !player.is_spectator()
                && player
                    .get_entity()
                    .pos
                    .load()
                    .squared_distance_to_vec(&target)
                    < max_distance_sq
        })
    }

    fn is_flammable(world: &Arc<World>, pos: &BlockPos) -> bool {
        world
            .get_block_state_if_loaded(pos)
            .is_some_and(BlockState::burnable)
    }

    fn has_flammable_neighbours(world: &Arc<World>, pos: &BlockPos) -> bool {
        BlockDirection::all()
            .iter()
            .any(|dir| Self::is_flammable(world, &pos.offset(dir.to_offset())))
    }

    fn can_resolve_fire_state_without_loading(world: &Arc<World>, pos: &BlockPos) -> bool {
        let (x, z) = (pos.0.x, pos.0.z);
        let loaded = |x: i32, z: i32| world.level.is_chunk_loaded(&Vector2::new(x >> 4, z >> 4));

        loaded(x, z)
            && (x & 15 != 0 || loaded(x - 1, z))
            && (x & 15 != 15 || loaded(x + 1, z))
            && (z & 15 != 0 || loaded(x, z - 1))
            && (z & 15 != 15 || loaded(x, z + 1))
    }

    fn ignite_fire_if_possible(world: &Arc<World>, fire_pos: &BlockPos, state_pos: &BlockPos) {
        if !Self::can_resolve_fire_state_without_loading(world, state_pos) {
            return;
        }

        let fire_state_id = fire::get_state(world, state_pos);
        world.set_block_state(fire_pos, fire_state_id, BlockFlags::NOTIFY_ALL);
    }

    /// What lava at `block_pos` turns into, because of the blocks around it.
    fn get_formed_block(
        world: &Arc<World>,
        block_pos: &BlockPos,
        is_source: bool,
    ) -> Option<&'static Block> {
        let below_is_soul_soil = world
            .get_block(&block_pos.offset(BlockDirection::Down.to_offset()))
            .works_like(&Block::SOUL_SOIL);

        for dir in BlockDirection::all() {
            // Vanilla tests every direction but Down here. Lava landing in water
            // below is turned to stone by `spread_to`, not by this scan, so Down
            // is skipped rather than ending it - a lava block with water beneath
            // *and* water beside it still forms cobblestone.
            if dir == BlockDirection::Down {
                continue;
            }

            let neighbor_pos = block_pos.offset(dir.to_offset());
            if world
                .get_fluid(&neighbor_pos)
                .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
            {
                return Some(if is_source {
                    &Block::OBSIDIAN
                } else {
                    &Block::COBBLESTONE
                });
            }
            if below_is_soul_soil && world.get_block(&neighbor_pos).works_like(&Block::BLUE_ICE) {
                return Some(&Block::BASALT);
            }
        }
        None
    }

    fn receive_neighbor_fluids(world: &Arc<World>, block_pos: &BlockPos) -> bool {
        let is_source = world.get_block_state_id(block_pos) == Block::LAVA.default_state.id;
        let Some(block) = Self::get_formed_block(world, block_pos, is_source) else {
            return true;
        };
        let keeps_flowing = form_from_fluid(world, block_pos, &Block::LAVA, block);
        // A generator can't make more obsidian, because that used up the lava.
        if !block.works_like(&Block::OBSIDIAN) && world.get_block(block_pos) != &Block::LAVA {
            world.start_generator_wait(block_pos, false);
        }
        if let Some(keeps_flowing) = keeps_flowing {
            return keeps_flowing;
        }
        world.sync_world_event(WorldEvent::LavaFizz, *block_pos, 0);
        false
    }

    /// Whether lava that flows into the block forms another one there.
    fn forms_block_in(world: &Arc<World>, pos: &BlockPos, direction: BlockDirection) -> bool {
        if direction == BlockDirection::Down
            && world
                .get_fluid(pos)
                .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
        {
            return world.get_block(pos) == &Block::WATER;
        }
        Self::get_formed_block(world, pos, false).is_some()
    }

    /// Lets the lava next to the block flow into it now, if that forms another block there.
    pub(crate) fn generate_block(world: &Arc<World>, pos: &BlockPos) {
        let fluid = &Fluid::LAVA;
        for direction in iter::once(BlockDirection::Down).chain(HORIZONTAL_DIRECTIONS) {
            let from_pos = pos.offset(direction.opposite().to_offset());
            if world.get_block(&from_pos) == &Block::LAVA
                && Self::forms_block_in(world, pos, direction)
                && let Some(props) = Self.get_spread_toward(world, fluid, &from_pos, direction)
                && !props.is_source()
            {
                Self.spread_to(world, fluid, &from_pos, direction, props);
                return;
            }
        }
    }
}

impl FluidBehaviour for FlowingLava {
    fn placed(&self, world: &Arc<World>, fluid: &'static Fluid, block_pos: &BlockPos) {
        if Self::receive_neighbor_fluids(world, block_pos) {
            let flow_speed = self.get_flow_speed(world);
            world.schedule_fluid_tick(fluid, *block_pos, flow_speed, TickPriority::Normal);
        }
    }

    fn on_scheduled_tick(&self, world: &Arc<World>, _fluid: &'static Fluid, block_pos: &BlockPos) {
        self.on_scheduled_tick_internal(world, self.fluid(), block_pos);
    }

    fn on_neighbor_update(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        block_pos: &BlockPos,
        _notify: bool,
    ) {
        if Self::receive_neighbor_fluids(world, block_pos) {
            let flow_speed = self.get_flow_speed(world);
            world.schedule_fluid_tick(fluid, *block_pos, flow_speed, TickPriority::Normal);
        }
    }

    fn on_entity_collision(&self, effects: &mut InsideBlockEffects) {
        effects.apply(InsideBlockEffectType::ClearFreeze);
        effects.apply(InsideBlockEffectType::LavaIgnite);
        effects.run_after(InsideBlockEffectType::LavaIgnite, |entity| {
            entity.lava_hurt(entity);
        });
    }

    fn random_tick(&self, _fluid: &'static Fluid, world: &Arc<World>, block_pos: &BlockPos) {
        if !Self::can_spread_fire_around(world, block_pos) {
            return;
        }

        let random = world.random();
        let passes = random.next_bounded_i32(3);
        if passes > 0 {
            let mut test_pos = *block_pos;

            for _ in 0..passes {
                test_pos = test_pos.offset(Vector3::new(
                    random.next_bounded_i32(3) - 1,
                    1,
                    random.next_bounded_i32(3) - 1,
                ));

                let Some(state_id) = world.get_block_state_id_if_loaded(&test_pos) else {
                    return;
                };

                let (block, state) = BlockState::from_id_with_block(state_id);
                if state.is_air() {
                    if Self::has_flammable_neighbours(world, &test_pos) {
                        Self::ignite_fire_if_possible(world, &test_pos, &test_pos);
                        return;
                    }
                } else if block.has_tag(&tag::Block::MINECRAFT_BLOCKS_LAVA_FIRE_SPREAD) {
                    return;
                }
            }
        } else {
            for _ in 0..3 {
                let test_pos = block_pos.offset(Vector3::new(
                    random.next_bounded_i32(3) - 1,
                    0,
                    random.next_bounded_i32(3) - 1,
                ));

                let Some(test_state) = world.get_block_state_if_loaded(&test_pos) else {
                    return;
                };

                let above_pos = test_pos.up();
                if test_state.burnable()
                    && world
                        .get_block_state_if_loaded(&above_pos)
                        .is_some_and(BlockState::is_air)
                {
                    Self::ignite_fire_if_possible(world, &above_pos, &test_pos);
                }
            }
        }
    }
}

impl FlowingFluid for FlowingLava {
    fn fluid(&self) -> &'static Fluid {
        &Fluid::LAVA
    }

    /// Determines if lava can convert to source blocks based on game rules.
    fn can_convert_to_source(&self, world: &Arc<World>) -> bool {
        world.level_info.load().game_rules.lava_source_conversion
    }

    fn roll_spread_delay(
        &self,
        world: &World,
        pos: &BlockPos,
        old_props: FlowingFluidProperties,
        new_props: FlowingFluidProperties,
    ) {
        if old_props.falling == Falling::False
            && new_props.falling == Falling::False
            && new_props.level.to_index() > old_props.level.to_index()
            && !self.has_fluid_at(self.fluid(), world.get_block_state_id(&pos.up()))
        {
            world.random().skip(1);
        }
    }

    fn before_destroying_block(&self, world: &Arc<World>, pos: &BlockPos) {
        world.sync_world_event(WorldEvent::LavaFizz, *pos, 0);
    }

    fn spread_to(
        &self,
        world: &Arc<World>,
        fluid: &'static Fluid,
        from_pos: &BlockPos,
        direction: BlockDirection,
        new_props: FlowingFluidProperties,
    ) {
        let pos = &from_pos.offset(direction.to_offset());
        if world.is_generator_waiting(pos) && Self::forms_block_in(world, pos, direction) {
            // The world does it once the time is over. This tick is for the case that the chunk
            // unloads before that.
            let flow_speed = self.get_flow_speed(world);
            world.schedule_fluid_tick(fluid, *from_pos, flow_speed, TickPriority::Normal);
            return;
        }
        let current_state_id = world.get_block_state_id(pos);
        let block = Block::from_state_id(current_state_id);

        // Vanilla `LavaFluid.spreadTo` down into water: water turns to stone, and it fizzes.
        if direction == BlockDirection::Down
            && world
                .get_fluid(pos)
                .has_tag(&puffkin_data::tag::Fluid::MINECRAFT_WATER)
        {
            if block != &Block::WATER
                || form_from_fluid(world, pos, &Block::WATER, &Block::STONE).is_none()
            {
                world.sync_world_event(WorldEvent::LavaFizz, *pos, 0);
            }
            if block == &Block::WATER && world.get_block(pos) != &Block::WATER {
                world.start_generator_wait(pos, true);
            }
            return;
        }

        self.apply_spread(world, fluid, from_pos, direction, new_props);
    }
}
