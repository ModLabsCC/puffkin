//! Bell rules that villagers share with the block.

use crate::Arc;
use crate::block::entities::bell::BellBlockEntity;
use crate::world::World;
use crate::world::game_event::GameEventContext;
use puffkin_data::Block;
use puffkin_data::HorizontalFacingExt;
use puffkin_data::block_properties::{BellLikeProperties, HorizontalFacing};
use puffkin_data::game_event::GameEvent;
use puffkin_data::sound::Sound;
use puffkin_data::sound::SoundCategory;
use puffkin_util::math::position::BlockPos;

pub fn ring_bell(
    position: BlockPos,
    world: &Arc<World>,
    hit_direction: Option<HorizontalFacing>,
    entity: Option<Arc<dyn crate::entity::EntityBase>>,
) -> bool {
    let mut event = crate::plugin::block::bell_ring::BellRingEvent {
        block_pos: position,
        world: world.clone(),
        direction: hit_direction.map(|d| d.to_block_direction()),
        entity,
        cancelled: false,
    };
    if let Some(server) = world.server.upgrade() {
        event = server.plugin_manager.fire_blocking(&server, event);
    }
    if event.cancelled {
        return false;
    }

    let (block, state_id) = world.get_block_and_state_id(&position);
    if !block.works_like(&Block::BELL) {
        return false;
    }
    let Some(block_entity) = world.get_block_entity(&position) else {
        return false;
    };
    let Some(bell) = block_entity.as_any().downcast_ref::<BellBlockEntity>() else {
        return false;
    };

    let props = BellLikeProperties::from_state_id(state_id);
    let direction = hit_direction.unwrap_or(props.facing);
    bell.activate(world, direction);

    world.play_sound_fine(
        Sound::BlockBellUse,
        SoundCategory::Blocks,
        &position.to_centered_f64(),
        2.0,
        1.0,
    );
    world.emit_game_event_with_context(
        GameEvent::BlockChange.name(),
        position.to_centered_f64(),
        &GameEventContext::new(event.entity.as_deref(), None),
    );

    true
}
