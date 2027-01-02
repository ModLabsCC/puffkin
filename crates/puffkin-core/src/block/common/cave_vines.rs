//! Cave vine rules that foxes share with the block.

use crate::entity::EntityBase;
use crate::world::game_event::GameEventContext;
use puffkin_data::block_properties::{CaveVinesLikeProperties, CaveVinesPlantLikeProperties};
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{Block, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_world::world::BlockFlags;

#[must_use]
pub fn has_glow_berries(block: &Block, state_id: BlockStateId) -> bool {
    if block.works_like(&Block::CAVE_VINES) {
        CaveVinesLikeProperties::from_state_id(state_id).berries
    } else {
        block == &Block::CAVE_VINES_PLANT
            && CaveVinesPlantLikeProperties::from_state_id(state_id).berries
    }
}

/// Harvests glow berries from `CAVE_VINES` or `CAVE_VINES_PLANT`, returning `true` when picked.
/// Mirrors vanilla `CaveVines.use`.
pub fn pick_berries(
    world: &std::sync::Arc<crate::world::World>,
    pos: &BlockPos,
    picker: Option<&dyn EntityBase>,
) -> bool {
    let (block, state_id) = world.get_block_and_state_id(pos);
    let new_state = if block.works_like(&Block::CAVE_VINES) {
        let mut props = CaveVinesLikeProperties::from_state_id(state_id);
        if !props.berries {
            return false;
        }
        props.berries = false;
        props.to_state_id(block)
    } else if block == &Block::CAVE_VINES_PLANT {
        let mut props = CaveVinesPlantLikeProperties::from_state_id(state_id);
        if !props.berries {
            return false;
        }
        props.berries = false;
        props.to_state_id(block)
    } else {
        return false;
    };

    drop_berries(world, pos, state_id, picker);
    let pitch = world.random().next_inbetween_f32(0.8, 1.2);
    world.play_sound_fine(
        Sound::BlockCaveVinesPickBerries,
        SoundCategory::Blocks,
        &pos.to_centered_f64(),
        1.0,
        pitch,
    );
    world.set_block_state(pos, new_state, BlockFlags::NOTIFY_ALL);
    world.emit_game_event_with_context(
        GameEvent::BlockChange.name(),
        pos.to_centered_f64(),
        &GameEventContext::new(picker, None),
    );
    true
}

pub fn drop_berries(
    world: &std::sync::Arc<crate::world::World>,
    pos: &BlockPos,
    state_id: BlockStateId,
    picker: Option<&dyn EntityBase>,
) {
    let drops = world
        .get_loot_table("minecraft:harvest/cave_vine")
        .map_or_else(
            || vec![ItemStack::new(1, &Item::GLOW_BERRIES)],
            |handle| {
                let params = crate::world::loot::LootContextParameters {
                    world: Some(world),
                    position: Some(pos.to_centered_f64()),
                    block_state: Some(puffkin_data::BlockState::from_id(state_id)),
                    this_entity: picker,
                    ..Default::default()
                };
                crate::world::loot::generate_loot_from_handle(&handle, 0, &params)
            },
        );
    for stack in drops {
        world.drop_stack(pos, stack);
    }
}
