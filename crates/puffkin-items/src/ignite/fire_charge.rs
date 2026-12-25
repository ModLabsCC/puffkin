use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::Sound;
use puffkin_data::sound::SoundCategory;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

use crate::ignite::ignition::Ignition;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::plugin::api::events::world::portal_create::{PortalCreateEvent, PortalType};
use puffkin_core::server::Server;

pub struct FireChargeItem;

impl ItemMetadata for FireChargeItem {
    fn ids() -> Box<[u16]> {
        [Item::FIRE_CHARGE.id].into()
    }
}

impl ItemBehaviour for FireChargeItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        let world = player.world();
        let server_ref = world.server.upgrade();
        if let Some(server_ref) = server_ref {
            let player_arc = world.get_player_by_uuid(player.gameprofile.id);
            let mut event =
                puffkin_core::plugin::api::events::block::block_ignite::BlockIgniteEvent::new(
                    location,
                    &puffkin_data::Block::FIRE,
                    player_arc,
                );
            event = server_ref.plugin_manager.fire_blocking(&server_ref, event);
            let mut portal_event = PortalCreateEvent::new(location, PortalType::Nether);
            portal_event = server_ref
                .plugin_manager
                .fire_blocking(&server_ref, portal_event);
            if event.cancelled || portal_event.cancelled {
                return BlockActionResult::Fail;
            }
        }

        let fire_pos = location.offset(face.to_offset());
        let ignited = Ignition::ignite_by_player(
            &world,
            player,
            location,
            fire_pos,
            block,
            fire_pos,
            |pos| {
                let random = world.random();
                let pitch = (random.next_f32() - random.next_f32()) * 0.2 + 1.0;
                world.play_sound_fine(
                    Sound::ItemFirechargeUse,
                    SoundCategory::Blocks,
                    &pos.to_centered_f64(),
                    1.0,
                    pitch,
                );
            },
        );

        if ignited.is_some() {
            if player.gamemode.load() != puffkin_util::GameMode::Creative {
                item.decrement(1);
            }
            BlockActionResult::Success
        } else {
            BlockActionResult::Fail
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
