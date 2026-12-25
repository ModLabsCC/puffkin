use std::sync::Arc;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::decoration::leash_knot::LeashKnotEntity;
use puffkin_core::entity::player::Player;
use puffkin_core::entity::{can_have_a_leash_attached_to, leashable_in_area};
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::Taggable;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub struct LeadItem;

impl LeadItem {
    pub fn bind_player_mobs(
        player: &Player,
        world: &Arc<World>,
        pos: BlockPos,
    ) -> BlockActionResult {
        let center = pos.to_centered_f64();
        let entities_to_leash = leashable_in_area(world, center, player.entity_id());
        if entities_to_leash.is_empty() {
            return BlockActionResult::Pass;
        }

        let existing_knot = LeashKnotEntity::get_knot(world, pos);
        let active_knot = existing_knot
            .clone()
            .unwrap_or_else(|| LeashKnotEntity::create_knot(world, pos));
        let mut any_leashed = false;
        for leashable in entities_to_leash {
            if can_have_a_leash_attached_to(leashable.as_ref(), active_knot.as_ref())
                && leashable
                    .get_entity()
                    .leash_to_if_held_by(player.entity_id(), &active_knot)
            {
                any_leashed = true;
            }
        }

        if any_leashed {
            LeashKnotEntity::play_placement_sound(active_knot.get_entity());
            world.emit_game_event(GameEvent::BlockAttach.name(), center);
            return BlockActionResult::SuccessServer;
        }

        if existing_knot.is_none() {
            active_knot.get_entity().remove();
        }
        BlockActionResult::Pass
    }
}

impl ItemMetadata for LeadItem {
    fn ids() -> Box<[u16]> {
        [Item::LEAD.id].into()
    }
}

impl ItemBehaviour for LeadItem {
    fn use_on_block(
        &self,
        _item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        _face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        if !block.has_tag(&puffkin_data::tag::Block::MINECRAFT_FENCES) {
            return BlockActionResult::Pass;
        }
        Self::bind_player_mobs(player, &player.world(), location)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
