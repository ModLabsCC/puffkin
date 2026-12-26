pub mod flowing_trait;
pub mod lava;
pub mod pathfinder;
pub mod physics;
pub mod water;

// Re-export for backward compatibility
pub mod flowing {
    pub use super::flowing_trait::*;
    pub use super::pathfinder::*;
    pub use super::physics::*;
}

use crate::entity::block_effects::InsideBlockEffects;
use crate::world::World;
use puffkin_data::{
    Block, BlockState, BlockStateId,
    block_properties::{CampfireLikeProperties, CandleLikeProperties},
    fluid::{FlowingFluidProperties, Fluid},
    game_event::GameEvent,
    sound::{Sound, SoundCategory},
    tag::{self, Taggable},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::{
    tick::TickPriority,
    world::{BlockFlags, ShapeUpdateLevel},
};
use std::sync::Arc;

/// Fires `BlockFormEvent` and places the listener's block if the fluid is unchanged.
/// Returns `None` once placed, else whether the fluid is still there.
pub(crate) fn form_from_fluid(
    world: &Arc<World>,
    pos: &BlockPos,
    fluid_block: &'static puffkin_data::Block,
    formed: &'static puffkin_data::Block,
) -> Option<bool> {
    let state_id = world.get_block_state_id(pos);
    let event = crate::plugin::api::events::block::block_form::BlockFormEvent::new(
        world.clone(),
        *pos,
        formed,
    );
    if let Some(event) = world.fire_block_event(pos, fluid_block, event)
        && world
            .set_block_state_if(
                pos,
                event.block.default_state.id,
                puffkin_world::world::BlockFlags::NOTIFY_ALL,
                |id| id == state_id,
            )
            .is_some()
    {
        return None;
    }
    let current = world.get_block_state_id(pos);
    Some(current != state_id && puffkin_data::Block::from_state_id(current) == fluid_block)
}

/// Vanilla `LiquidBlockContainer.placeLiquid` with source water, for a waterloggable block.
pub fn place_source_water(world: &Arc<World>, pos: &BlockPos, state: &BlockState) {
    let block = state.id.to_block();
    let Some(mut state_id) = block.set_waterlogged(state.id, true) else {
        return;
    };
    let extinguish_sound = if block.has_tag(&tag::Block::MINECRAFT_CAMPFIRES) {
        let mut props = CampfireLikeProperties::from_state_id(state_id);
        let was_lit = std::mem::take(&mut props.lit);
        state_id = props.to_state_id(block);
        was_lit.then_some(Sound::EntityGenericExtinguishFire)
    } else if block.has_tag(&tag::Block::MINECRAFT_CANDLES) {
        let mut props = CandleLikeProperties::from_state_id(state_id);
        let was_lit = std::mem::take(&mut props.lit);
        state_id = props.to_state_id(block);
        was_lit.then_some(Sound::BlockCandleExtinguish)
    } else {
        None
    };
    if let Some(sound) = extinguish_sound {
        world.play_sound(sound, SoundCategory::Blocks, &pos.to_centered_f64());
        world.emit_game_event(GameEvent::BlockChange.name(), pos.to_centered_f64());
    }
    world.set_block_state(pos, state_id, BlockFlags::NOTIFY_ALL);
    world.schedule_fluid_tick(
        &Fluid::WATER,
        *pos,
        Fluid::WATER.flow.tick_delay,
        TickPriority::Normal,
    );
}

/// Schedules the fluid tick of a shape update: vanilla `LiquidBlock.updateShape` next to a source,
/// and the `updateShape` of every waterlogged block.
pub(crate) fn update_fluid_shape(
    level: &dyn ShapeUpdateLevel,
    world: Option<&Arc<World>>,
    pos: &BlockPos,
    state_id: BlockStateId,
    neighbor_state_id: BlockStateId,
) {
    let is_source = |id| Fluid::fluid_state_of(id).1.is_source;
    let fluid = Fluid::of_block_state(state_id);
    let flows = if FlowingFluidProperties::from_state_id(state_id, fluid).is_some() {
        is_source(state_id) || is_source(neighbor_state_id)
    } else {
        state_id.is_waterlogged() || state_id.to_block() == &Block::BUBBLE_COLUMN
    };
    if flows {
        let fast_lava = world.is_some_and(|world| world.dimension.fast_lava);
        level.schedule_fluid_tick(fluid, *pos, i32::from(fluid.flow_in(fast_lava).tick_delay));
    }
}

pub trait FluidBehaviour: Send + Sync {
    fn placed(&self, _world: &Arc<World>, _fluid: &'static Fluid, _block_pos: &BlockPos) {}

    fn on_neighbor_update(
        &self,
        _world: &Arc<World>,
        _fluid: &'static Fluid,
        _block_pos: &BlockPos,
        _notify: bool,
    ) {
    }

    fn on_entity_collision(&self, _effects: &mut InsideBlockEffects) {}

    fn on_scheduled_tick(
        &self,
        _world: &Arc<World>,
        _fluid: &'static Fluid,
        _block_pos: &BlockPos,
    ) {
    }

    fn random_tick(&self, _fluid: &'static Fluid, _world: &Arc<World>, _block_pos: &BlockPos) {}
}
