use std::any::Any;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::server::Server;
use puffkin_core::world::game_event::GameEventContext;
use puffkin_data::block_properties::BlockProperties;
use puffkin_data::block_properties::CaveVinesLikeProperties;
use puffkin_data::block_properties::KelpLikeProperties;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{Block, BlockDirection, BlockState, BlockStateId};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

pub struct ShearsItem;

impl ItemMetadata for ShearsItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::SHEARS.id])
    }
}

impl ItemBehaviour for ShearsItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        _face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        let world = player.world();
        let state_id = world.get_block_state_id(&location);

        if handle_growing_plant(item, player, &location, block, state_id) {
            BlockActionResult::Success
        } else {
            BlockActionResult::Pass
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn handle_growing_plant(
    item: &mut ItemStack,
    player: &Player,
    location: &BlockPos,
    block: &Block,
    state_id: BlockStateId,
) -> bool {
    let new_state_id = if KelpLikeProperties::handles_block_id(block.id) {
        let mut props = KelpLikeProperties::from_state_id(state_id);
        if props.age >= 25 {
            return false;
        }
        props.age = 25;
        props.to_state_id(block)
    } else if CaveVinesLikeProperties::handles_block_id(block.id) {
        let mut props = CaveVinesLikeProperties::from_state_id(state_id);
        if props.age >= 25 {
            return false;
        }
        props.age = 25;
        props.to_state_id(block)
    } else {
        return false;
    };

    let world = player.world();
    world.play_block_sound_expect(
        player,
        Sound::BlockGrowingPlantCrop,
        SoundCategory::Blocks,
        *location,
    );
    world.set_block_state(location, new_state_id, BlockFlags::NOTIFY_ALL);
    world.emit_game_event_with_context(
        GameEvent::BlockChange.name(),
        location.to_centered_f64(),
        &GameEventContext::new(Some(player), Some(BlockState::from_id(new_state_id))),
    );
    // The use handler writes the stack back to the hand and counts the break.
    let _ = player.damage_item_stack(item, 1);
    true
}
