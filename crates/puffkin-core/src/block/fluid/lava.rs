use super::flowing_trait::FlowingFluid;
use super::form_from_fluid;
use crate::{
    block::{FluidMetadata, blocks::fire::FireBlockBase, fluid::FluidBehaviour},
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
use std::sync::Arc;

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

        let fire_state_id = FireBlockBase::get_state(world, state_pos);
        world.set_block_state(fire_pos, fire_state_id, BlockFlags::NOTIFY_ALL);
    }

    fn receive_neighbor_fluids(world: &Arc<World>, block_pos: &BlockPos) -> bool {
        // Logic to determine if we should replace the fluid with any of (cobble, obsidian, stone, etc.)
        let below_is_soul_soil = world
            .get_block(&block_pos.offset(BlockDirection::Down.to_offset()))
            == &Block::SOUL_SOIL;
        let is_still = world.get_block_state_id(block_pos) == Block::LAVA.default_state.id;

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
                let block = if is_still {
                    &Block::OBSIDIAN
                } else {
                    &Block::COBBLESTONE
                };
                if let Some(keeps_flowing) = form_from_fluid(world, block_pos, &Block::LAVA, block)
                {
                    return keeps_flowing;
                }
                world.sync_world_event(WorldEvent::LavaFizz, *block_pos, 0);
                return false;
            }
            if below_is_soul_soil && world.get_block(&neighbor_pos) == &Block::BLUE_ICE {
                if let Some(keeps_flowing) =
                    form_from_fluid(world, block_pos, &Block::LAVA, &Block::BASALT)
                {
                    return keeps_flowing;
                }
                world.sync_world_event(WorldEvent::LavaFizz, *block_pos, 0);
                return false;
            }
        }
        true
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
            return;
        }

        self.apply_spread(world, fluid, from_pos, direction, new_props);
    }
}
