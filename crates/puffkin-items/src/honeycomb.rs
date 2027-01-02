use puffkin_core::block::entities::sign::SignEntityRef;
use puffkin_core::item::SignApplicator;
use std::sync::Arc;

use puffkin_core::block::UseWithItemArgs;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::block_properties::{
    ChestLikeProperties, ChestType, DoubleBlockHalf, OakDoorLikeProperties,
};
use puffkin_data::block_transformer::get_waxed;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::tag::Taggable;
use puffkin_data::world::WorldEvent;
use puffkin_data::{Block, tag};
use puffkin_data::{BlockDirection, BlockId};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

pub struct HoneyCombItem;

impl ItemMetadata for HoneyCombItem {
    fn ids() -> Box<[u16]> {
        [Item::HONEYCOMB.id].into()
    }
}

impl ItemBehaviour for HoneyCombItem {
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
        if try_wax_block(&world, Some(player), location, block) {
            item.decrement_unless_creative(player.gamemode.load(), 1);
            BlockActionResult::Success
        } else {
            BlockActionResult::Pass
        }
    }

    fn as_sign_applicator(&self) -> Option<&dyn SignApplicator> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Waxes the block at `location` if it has a waxed equivalent, emitting the wax
/// particles and sound on success.
pub fn try_wax_block(
    world: &Arc<World>,
    source: Option<&Player>,
    location: BlockPos,
    block: &Block,
) -> bool {
    let Some(replacement) = get_waxed(block.id) else {
        return false;
    };
    let new_block = replacement.to_block();
    let current_state_id = world.get_block_state_id(&location);
    let new_state_id = new_block.with_properties_of(block, current_state_id);

    if block.has_tag(&tag::Block::MINECRAFT_DOORS) {
        let door_props = OakDoorLikeProperties::from_state_id(current_state_id);
        let other_half_pos = match door_props.half {
            DoubleBlockHalf::Lower => location.up(),
            DoubleBlockHalf::Upper => location.down(),
        };
        let (other_block, other_state_id) = world.get_block_and_state_id(&other_half_pos);
        if other_block == block {
            let other_new_state_id = new_block.with_properties_of(other_block, other_state_id);
            world.set_block_state(
                &other_half_pos,
                other_new_state_id,
                BlockFlags::NOTIFY_LISTENERS | BlockFlags::FORCE_STATE,
            );
        }
    } else if matches!(
        block.base_id(),
        BlockId::COPPER_CHEST
            | BlockId::EXPOSED_COPPER_CHEST
            | BlockId::WEATHERED_COPPER_CHEST
            | BlockId::OXIDIZED_COPPER_CHEST
    ) {
        let chest_props = ChestLikeProperties::from_state_id(current_state_id);
        if chest_props.r#type != ChestType::Single {
            let neighbor_dir = match chest_props.r#type {
                ChestType::Left => chest_props.facing.rotate_clockwise(),
                ChestType::Right => chest_props.facing.rotate_counter_clockwise(),
                ChestType::Single => chest_props.facing,
            };
            let neighbor_pos = location.offset(neighbor_dir.to_offset());
            let (neighbor_block, neighbor_state_id) = world.get_block_and_state_id(&neighbor_pos);
            if let Some(neighbor_waxed) = get_waxed(neighbor_block.id) {
                let neighbor_new_block = neighbor_waxed.to_block();
                let neighbor_new_state =
                    neighbor_new_block.with_properties_of(neighbor_block, neighbor_state_id);
                world.set_block_state(
                    &neighbor_pos,
                    neighbor_new_state,
                    BlockFlags::NOTIFY_LISTENERS,
                );
                world.emit_game_event(GameEvent::BlockChange.name(), neighbor_pos.to_f64());
                world.sync_world_event_from(source, WorldEvent::ParticlesWaxOn, neighbor_pos, 0);
                play_wax_on_sound(world, source, location);
            }
        }
    }

    world.set_block_state(&location, new_state_id, BlockFlags::NOTIFY_ALL);
    world.emit_game_event(GameEvent::BlockChange.name(), location.to_f64());
    world.sync_world_event_from(source, WorldEvent::ParticlesWaxOn, location, 0);
    play_wax_on_sound(world, source, location);
    true
}

/// The player who waxed already heard it on their client.
fn play_wax_on_sound(world: &World, source: Option<&Player>, location: BlockPos) {
    let (sound, category) = (Sound::ItemHoneycombWaxOn, SoundCategory::Blocks);
    match source {
        Some(player) => world.play_block_sound_expect(player, sound, category, location),
        None => world.play_block_sound(sound, category, location),
    }
}

impl SignApplicator for HoneyCombItem {
    fn try_apply_to_sign(
        &self,
        args: &UseWithItemArgs<'_>,
        block_entity: &Arc<dyn BlockEntity>,
        sign: &SignEntityRef<'_>,
        _is_front_text: bool,
    ) -> BlockActionResult {
        if sign.is_waxed() {
            return BlockActionResult::PassToDefaultBlockAction;
        }
        sign.set_waxed(true);

        args.world.update_block_entity(block_entity);
        args.world
            .sync_world_event(WorldEvent::ParticlesWaxOn, *args.position, 0);
        play_wax_on_sound(args.world, None, *args.position);

        BlockActionResult::Success
    }
}
