use std::any::Any;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::server::Server;
use puffkin_data::data_component_impl::{LodestoneTarget, LodestoneTrackerImpl};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::screen_handler::ScreenHandler;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub struct CompassItem;

impl ItemMetadata for CompassItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::COMPASS.id, Item::RECOVERY_COMPASS.id])
    }
}

impl ItemBehaviour for CompassItem {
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
        if block.works_like(&Block::LODESTONE) && item.item.works_like(&Item::COMPASS) {
            let world = player.world();
            world.play_sound_fine(
                Sound::ItemLodestoneCompassLock,
                SoundCategory::Players,
                &location.to_f64(),
                1.0,
                1.0,
            );

            let tracker = LodestoneTrackerImpl {
                target: Some(LodestoneTarget {
                    dimension: world.world_key().to_string(),
                    x: location.0.x,
                    y: location.0.y,
                    z: location.0.z,
                }),
                tracked: true,
            };

            let gamemode = player.gamemode.load();
            if gamemode != puffkin_util::GameMode::Creative && item.item_count == 1 {
                item.set_data_component(tracker);
            } else {
                let mut new_compass = item.transmute_copy(&Item::COMPASS, 1);
                new_compass.set_data_component(tracker);
                item.decrement_unless_creative(gamemode, 1);
                let was_added = player.inventory.insert_stack_anywhere(&mut new_compass);
                if !was_added && !new_compass.is_empty() {
                    world.drop_stack(&player.position().to_block_pos(), new_compass);
                }
            }
            player
                .player_screen_handler
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .send_content_updates();
            BlockActionResult::Success
        } else {
            BlockActionResult::Pass
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
