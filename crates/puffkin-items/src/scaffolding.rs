use puffkin_core::block::common::scaffolding;
use std::any::Any;

use puffkin_data::item::Item;
use puffkin_data::{Block, BlockDirection, HorizontalFacingExt};

use puffkin_core::block::BlockPlaceContext;
use puffkin_core::block::common::scaffolding::STABILITY_MAX_DISTANCE;
use puffkin_core::block::placement::{PlacementTarget, can_replace_with_other_block};
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::world::World;

pub struct ScaffoldingBlockItem;

impl ItemMetadata for ScaffoldingBlockItem {
    fn ids() -> Box<[u16]> {
        [Item::SCAFFOLDING.id].into()
    }
}

impl ItemBehaviour for ScaffoldingBlockItem {
    fn update_placement_context(
        &self,
        world: &World,
        player: &Player,
        place_context: &BlockPlaceContext,
        target: PlacementTarget,
    ) -> Option<PlacementTarget> {
        let pos = target.position;
        if !world.get_block(&pos).works_like(&Block::SCAFFOLDING) {
            return (scaffolding::get_distance(world, &pos) != STABILITY_MAX_DISTANCE)
                .then_some(target);
        }

        let entity = player.get_entity();
        let direction = if entity.is_sneaking() {
            if place_context.inside_block {
                target.clicked_face.opposite()
            } else {
                target.clicked_face
            }
        } else if target.clicked_face == BlockDirection::Up {
            entity.get_horizontal_facing().to_block_direction()
        } else {
            BlockDirection::Up
        };

        let mut horizontal_distance = 0;
        let mut placement_pos = pos.offset(direction.to_offset());
        while horizontal_distance < STABILITY_MAX_DISTANCE {
            if !world.is_in_build_limit(placement_pos) {
                let max_y = world.get_top_y();
                if placement_pos.0.y > max_y {
                    player.send_build_too_high_message(max_y);
                }
                break;
            }

            let (block, state) = world.get_block_and_state(&placement_pos);
            if !block.works_like(&Block::SCAFFOLDING) {
                if can_replace_with_other_block(block, state) {
                    return Some(PlacementTarget::at(world, placement_pos, direction));
                }
                break;
            }

            placement_pos = placement_pos.offset(direction.to_offset());
            if direction.is_horizontal() {
                horizontal_distance += 1;
            }
        }
        None
    }

    fn must_survive(&self) -> bool {
        false
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
