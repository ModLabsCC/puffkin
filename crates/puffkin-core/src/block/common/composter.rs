//! Composter rules that villagers share with the block.

use crate::{
    entity::{Entity, EntityBase, item::ItemEntity},
    world::{World, game_event::GameEventContext},
};
use puffkin_data::{
    Block, BlockState, BlockStateId,
    block_properties::ComposterLikeProperties,
    data_component_impl::CompostableImpl,
    entity::EntityType,
    game_event::GameEvent,
    item::Item,
    item_stack::ItemStack,
    sound::{Sound, SoundCategory},
};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

pub fn insert_item(
    source: Option<&dyn EntityBase>,
    state_id: BlockStateId,
    world: &Arc<World>,
    stack: &mut ItemStack,
    pos: &BlockPos,
) -> BlockStateId {
    let level = ComposterLikeProperties::from_state_id(state_id).level;
    let Some(chance) = stack
        .get_data_component::<CompostableImpl>()
        .map(|compostable| compostable.chance)
    else {
        return state_id;
    };
    if level >= 7 {
        return state_id;
    }

    // Vanilla picks from a weighted list with a total weight of 100.
    let chance = (chance * 100.0).round() as i32;
    let increased = level == 0 || chance >= 100 || world.random().next_bounded_i32(100) < chance;
    stack.decrement(1);
    if !increased {
        return state_id;
    }

    let block = Block::from_state_id(state_id);
    set_level_with_source(source, world, pos, state_id, block, level + 1)
}

pub fn set_level_with_source(
    source: Option<&dyn EntityBase>,
    world: &Arc<World>,
    location: &BlockPos,
    state_id: BlockStateId,
    block: &Block,
    level: u8,
) -> BlockStateId {
    let mut props = ComposterLikeProperties::from_state_id(state_id);
    props.level = level;
    let new_state_id = props.to_state_id(block);
    world.set_block_state(location, new_state_id, BlockFlags::NOTIFY_ALL);
    world.emit_game_event_with_context(
        GameEvent::BlockChange.name(),
        location.to_centered_f64(),
        &GameEventContext::new(source, Some(BlockState::from_id(new_state_id))),
    );
    new_state_id
}

pub fn extract_produce(
    source: Option<&dyn EntityBase>,
    state_id: BlockStateId,
    world: &Arc<World>,
    location: &BlockPos,
) -> BlockStateId {
    let block = Block::from_state_id(state_id);
    let item_position = {
        let random = world.random();
        location.to_centered_f64().add_raw(
            f64::from((random.next_f32() - 0.5) * 0.7),
            0.51,
            f64::from((random.next_f32() - 0.5) * 0.7),
        )
    };

    let item_entity = ItemEntity::new(
        Entity::new(world.clone(), item_position, &EntityType::ITEM),
        ItemStack::new(1, &Item::BONE_MEAL),
    );

    world.spawn_entity(Arc::new(item_entity));
    let empty_state_id = set_level_with_source(source, world, location, state_id, block, 0);
    world.play_sound_fine(
        Sound::BlockComposterEmpty,
        SoundCategory::Blocks,
        &location.to_centered_f64(),
        1.0,
        1.0,
    );
    empty_state_id
}
