use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::ItemBehaviour;
use puffkin_core::item::ItemMetadata;
use puffkin_core::server::Server;
use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

use crate::ignite::ignition::Ignition;

use puffkin_core::plugin::api::events::world::portal_create::{PortalCreateEvent, PortalType};

pub struct FlintAndSteelItem;

impl ItemMetadata for FlintAndSteelItem {
    fn ids() -> Box<[u16]> {
        [Item::FLINT_AND_STEEL.id].into()
    }
}

impl ItemBehaviour for FlintAndSteelItem {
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

        let play_sound = |pos: BlockPos| {
            let pitch = world.random().next_f32() * 0.4 + 0.8;
            world.play_sound_raw(
                puffkin_data::sound::Sound::ItemFlintandsteelUse as u16,
                puffkin_data::sound::SoundCategory::Players,
                &pos.to_centered_f64(),
                1.0,
                pitch,
            );
        };
        let Some(pos) = Ignition::ignite_by_player(
            &world,
            player,
            location,
            location.offset(face.to_offset()),
            block,
            location,
            |target| {
                if target == location {
                    play_sound(target);
                }
            },
        ) else {
            return BlockActionResult::Fail;
        };
        if pos != location {
            play_sound(pos);
        }
        if player.gamemode.load() != puffkin_util::GameMode::Creative {
            let _ = item.damage_item(1, world.random());
        }
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
