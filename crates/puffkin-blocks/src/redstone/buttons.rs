use puffkin_core::block::common::button;
use std::sync::Arc;

use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::BlockState;
use puffkin_data::BlockStateId;
use puffkin_data::HorizontalFacingExt;
use puffkin_data::block_properties::AttachFace;
use puffkin_data::game_event::GameEvent;
use puffkin_data::sound::SoundCategory;
use puffkin_macros::puffkin_block_from_tag;
use puffkin_util::math::position::BlockPos;
use puffkin_world::tick::{TickPriority, TickSpeed};
use puffkin_world::world::BlockFlags;

use crate::abstract_wall_mounting::WallMountedBlock;
use puffkin_core::block::common::lever::LeverLikePropertiesExt;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::block::{
    BlockBehaviour, CanPlaceAtArgs, EmitsRedstonePowerArgs, ExplodeArgs, GetRedstonePowerArgs,
    GetStateForNeighborUpdateArgs, NormalUseArgs, OnEntityCollisionArgs, OnPlaceArgs,
    OnScheduledTickArgs, OnStateReplacedArgs,
};
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::projectile::abstract_arrow::is_abstract_arrow;
use puffkin_core::world::World;

fn can_be_activated_by_arrows(block: &Block) -> bool {
    block
        .block_set_type
        .is_some_and(|set_type| set_type.can_button_be_activated_by_arrows)
}

/// The first arrow in the button's shape, if arrows can press the button.
fn arrow_on_button(
    world: &World,
    position: &BlockPos,
    block: &Block,
    state: &BlockState,
) -> Option<Arc<dyn EntityBase>> {
    if !can_be_activated_by_arrows(block) {
        return None;
    }
    let shape = state
        .get_block_outline_shapes_at(position)
        .reduce(|bounds, shape| bounds.minmax(&shape))?
        .at_pos(*position);
    world
        .get_entities_at_box(&shape)
        .into_iter()
        .find(|entity| is_abstract_arrow(entity.get_entity().entity_type))
}

#[puffkin_block_from_tag("minecraft:buttons")]
pub struct ButtonBlock;

impl BlockBehaviour for ButtonBlock {
    fn tick_speed(&self) -> TickSpeed {
        TickSpeed::Redstone
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        if button::press(args.world, args.position, Some(args.player.as_ref())) {
            BlockActionResult::Success
        } else {
            BlockActionResult::Consume
        }
    }

    fn explode(&self, args: ExplodeArgs<'_>) {
        if args.explosion.can_trigger_blocks(args.world) {
            button::press(args.world, args.position, None);
        }
    }

    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        if !button::ButtonLikeProperties::from_state_id(args.state.id).powered
            && let Some(arrow) = arrow_on_button(args.world, args.position, args.block, args.state)
        {
            button::press(args.world, args.position, Some(arrow.as_ref()));
        }
    }

    fn on_scheduled_tick(&self, args: OnScheduledTickArgs<'_>) {
        let state = args.world.get_block_state(args.position);
        let mut props = button::ButtonLikeProperties::from_state_id(state.id);
        if props.powered {
            if arrow_on_button(args.world, args.position, args.block, state).is_some() {
                args.world.schedule_block_tick(
                    args.block,
                    *args.position,
                    30,
                    TickPriority::Normal,
                );
            } else {
                props.powered = false;
                args.world.set_block_state(
                    args.position,
                    props.to_state_id(args.block),
                    BlockFlags::NOTIFY_ALL,
                );
                button::update_neighbors(args.world, args.position, props);
                if let Some(sound) = button::get_sound(args.block, false) {
                    args.world
                        .play_block_sound(sound, SoundCategory::Blocks, *args.position);
                }
                args.world.emit_game_event(
                    GameEvent::BlockDeactivate.name(),
                    args.position.to_centered_f64(),
                );
            }
        }
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let button_props = button::ButtonLikeProperties::from_state_id(args.state.id);
        if button_props.powered { 15 } else { 0 }
    }

    fn get_strong_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        let button_props = button::ButtonLikeProperties::from_state_id(args.state.id);
        if button_props.powered && button_props.get_direction() == args.direction {
            15
        } else {
            0
        }
    }

    fn on_state_replaced(&self, args: OnStateReplacedArgs<'_>) {
        if !args.moved {
            let button_props = button::ButtonLikeProperties::from_state_id(args.old_state_id);
            if button_props.powered {
                button::update_neighbors(args.world, args.position, button_props);
            }
        }
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        let mut props = button::ButtonLikeProperties::from_state_id(args.block.default_state.id);
        (props.face, props.facing) = WallMountedBlock::get_placement_face_for_args(self, &args);

        props.to_state_id(args.block)
    }

    fn can_place_at(&self, args: CanPlaceAtArgs<'_>) -> bool {
        WallMountedBlock::can_place_at_args(self, &args)
    }

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        WallMountedBlock::get_state_for_neighbor_update(self, args)
    }
}

impl WallMountedBlock for ButtonBlock {
    fn get_direction(&self, state_id: BlockStateId, _block: &Block) -> BlockDirection {
        let props = button::ButtonLikeProperties::from_state_id(state_id);
        match props.face {
            AttachFace::Floor => BlockDirection::Up,
            AttachFace::Ceiling => BlockDirection::Down,
            AttachFace::Wall => props.facing.to_block_direction(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_data::sound::Sound;

    #[test]
    fn stone_button_classification_matches_vanilla() {
        assert!(button::is_stone_button(&Block::STONE_BUTTON));
        assert!(button::is_stone_button(&Block::POLISHED_BLACKSTONE_BUTTON));
        assert!(!button::is_stone_button(&Block::OAK_BUTTON));
        assert!(!button::is_stone_button(&Block::SPRUCE_BUTTON));
        assert!(!button::is_stone_button(&Block::BIRCH_BUTTON));
        assert!(!button::is_stone_button(&Block::JUNGLE_BUTTON));
        assert!(!button::is_stone_button(&Block::ACACIA_BUTTON));
        assert!(!button::is_stone_button(&Block::DARK_OAK_BUTTON));
        assert!(!button::is_stone_button(&Block::MANGROVE_BUTTON));
        assert!(!button::is_stone_button(&Block::CHERRY_BUTTON));
        assert!(!button::is_stone_button(&Block::BAMBOO_BUTTON));
        assert!(!button::is_stone_button(&Block::CRIMSON_BUTTON));
        assert!(!button::is_stone_button(&Block::WARPED_BUTTON));
    }

    #[test]
    fn arrow_activation_comes_from_the_block_set_type() {
        assert!(!can_be_activated_by_arrows(&Block::STONE_BUTTON));
        assert!(!can_be_activated_by_arrows(
            &Block::POLISHED_BLACKSTONE_BUTTON
        ));
        assert!(can_be_activated_by_arrows(&Block::OAK_BUTTON));
        assert!(can_be_activated_by_arrows(&Block::CHERRY_BUTTON));
        assert!(can_be_activated_by_arrows(&Block::BAMBOO_BUTTON));
        assert!(can_be_activated_by_arrows(&Block::CRIMSON_BUTTON));
        assert!(can_be_activated_by_arrows(&Block::WARPED_BUTTON));
    }

    #[test]
    fn click_sound_comes_from_the_block_set_type() {
        assert_eq!(
            button::get_sound(&Block::STONE_BUTTON, true),
            Some(Sound::BlockStoneButtonClickOn)
        );
        assert_eq!(
            button::get_sound(&Block::POLISHED_BLACKSTONE_BUTTON, false),
            Some(Sound::BlockStoneButtonClickOff)
        );
        assert_eq!(
            button::get_sound(&Block::CHERRY_BUTTON, true),
            Some(Sound::BlockCherryWoodButtonClickOn)
        );
        assert_eq!(
            button::get_sound(&Block::BAMBOO_BUTTON, false),
            Some(Sound::BlockBambooWoodButtonClickOff)
        );
        assert_eq!(
            button::get_sound(&Block::CRIMSON_BUTTON, true),
            Some(Sound::BlockNetherWoodButtonClickOn)
        );
        assert_eq!(
            button::get_sound(&Block::WARPED_BUTTON, false),
            Some(Sound::BlockNetherWoodButtonClickOff)
        );
    }
}
