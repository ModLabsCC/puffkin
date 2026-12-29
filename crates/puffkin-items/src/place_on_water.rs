use std::any::Any;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_core::server::Server;
use puffkin_core::world::{BlockFlags, areas::rule};
use puffkin_data::fluid::Fluid;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::statistic::StatisticCategory;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_util::Hand;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;

pub struct PlaceOnWaterBlockItem;

impl ItemMetadata for PlaceOnWaterBlockItem {
    fn ids() -> Box<[u16]> {
        [Item::LILY_PAD.id, Item::FROGSPAWN.id].into()
    }
}

impl ItemBehaviour for PlaceOnWaterBlockItem {
    fn use_on_block(
        &self,
        _item: &mut ItemStack,
        _player: &Player,
        _location: BlockPos,
        _face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        _block: &Block,
        _server: &Server,
    ) -> BlockActionResult {
        // Vanilla PlaceOnWaterBlockItem.useOn returns PASS without calling BlockItem.useOn,
        // and instead places via use() after raycasting Fluid.SOURCE_ONLY.
        BlockActionResult::Fail
    }

    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let world = player.world();
        let (start_pos, end_pos) = self.get_start_and_end_pos_with_rotation(player, yaw, pitch);
        let hit = world.clip(&puffkin_world::clip::ClipContext::new(
            start_pos,
            end_pos,
            puffkin_world::clip::ClipBlock::Outline,
            puffkin_world::clip::ClipFluid::SourceOnly,
        ));
        if hit.is_miss {
            return BlockActionResult::Fail;
        }

        let hit_pos = hit.block_pos;
        let above_pos = hit_pos.up();
        if !world.is_in_build_limit(above_pos) {
            return BlockActionResult::Fail;
        }
        let above_state = world.get_block_state(&above_pos);
        if !above_state.is_air() || *world.get_fluid(&above_pos) != Fluid::EMPTY {
            return BlockActionResult::Fail;
        }

        let hit_block = world.get_block(&hit_pos);
        let hit_fluid = world.get_fluid(&hit_pos);
        // LilyPadBlock / FrogspawnBlock.mayPlaceOn
        let can_support = if item.works_like(&Item::LILY_PAD) {
            hit_fluid.has_tag(&tag::Fluid::MINECRAFT_SUPPORTS_LILY_PAD)
                || hit_block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_LILY_PAD)
        } else {
            hit_fluid.has_tag(&tag::Fluid::MINECRAFT_SUPPORTS_FROGSPAWN)
                || hit_block.has_tag(&tag::Block::MINECRAFT_SUPPORTS_FROGSPAWN)
        };
        if !can_support || !player.areas_allow(rule::BUILD, above_pos.to_centered_f64()) {
            return BlockActionResult::Fail;
        }

        let (placed_block, sound) = if item.works_like(&Item::LILY_PAD) {
            (&Block::LILY_PAD, Sound::BlockLilyPadPlace)
        } else {
            (&Block::FROGSPAWN, Sound::BlockFrogspawnPlace)
        };

        if world
            .set_block_state_if(
                &above_pos,
                placed_block.default_state.id,
                BlockFlags::NOTIFY_ALL,
                |current| current == above_state.id,
            )
            .is_none()
        {
            return BlockActionResult::Fail;
        }
        world.play_sound(sound, SoundCategory::Blocks, &above_pos.to_f64());
        world.emit_game_event_with_context(
            GameEvent::BlockPlace.name(),
            above_pos.to_centered_f64(),
            &puffkin_core::world::game_event::GameEventContext::new(
                Some(player),
                Some(world.get_block_state(&above_pos)),
            ),
        );

        let mut stack = player.inventory.get_stack_in_hand(hand);
        if !stack.is_empty() && stack.item.id == item.id {
            stack.decrement_unless_creative(player.gamemode.load(), 1);
            player.inventory.set_stack_in_hand(hand, stack.clone());
            let slot_index = match hand {
                Hand::Right => player.inventory.get_selected_slot() as usize,
                Hand::Left => PlayerInventory::OFF_HAND_SLOT,
            };
            player.sync_hand_slot(slot_index, stack);
        }
        player.increment_stat(StatisticCategory::Used, i32::from(item.id), 1);
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
