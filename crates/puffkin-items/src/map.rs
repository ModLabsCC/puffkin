use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::ItemBehaviour;
use puffkin_core::item::ItemMetadata;
use puffkin_core::server::Server;
use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::DataComponentImpl;
use puffkin_data::data_component_impl::MapIdImpl;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_data::statistic::StatisticCategory;
use puffkin_data::{
    Block, BlockDirection,
    tag::{self, Taggable},
};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_util::{GameMode, Hand};
use std::any::Any;

pub struct MapItem;

impl ItemMetadata for MapItem {
    fn ids() -> Box<[u16]> {
        [Item::MAP.id].into()
    }
}

impl ItemBehaviour for MapItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        self.normal_use_with_hand(item, player, 0.0, 0.0, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        item: &Item,
        player: &Player,
        _yaw: f32,
        _pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let Some(server) = player.world().server.upgrade() else {
            return BlockActionResult::Pass;
        };

        let inventory = player.inventory();
        let mut hand_stack = inventory.get_stack_in_hand(hand);
        if hand_stack.is_empty() || hand_stack.item.id != item.id {
            return BlockActionResult::Pass;
        }

        let pos = player.position();
        player.world().play_sound(
            Sound::UiCartographyTableTakeResult,
            SoundCategory::Players,
            &pos,
        );

        let map_id = server.next_map_id();
        let _ = server.map_manager.create_fresh_map(
            map_id,
            player.world().dimension.clone(),
            pos.x,
            pos.z,
            0, // Default scale
        );

        let mut filled_map = ItemStack::new(1, &Item::FILLED_MAP);
        filled_map.patch.push((
            DataComponent::MapId,
            Some(MapIdImpl { id: map_id }.to_dyn()),
        ));

        let slot_index = match hand {
            Hand::Right => inventory.get_selected_slot() as usize,
            Hand::Left => PlayerInventory::OFF_HAND_SLOT,
        };
        let gamemode = player.gamemode.load();
        if hand_stack.item_count == 1 && gamemode != GameMode::Creative {
            inventory.set_stack_in_hand(hand, filled_map.clone());
            player.sync_hand_slot(slot_index, filled_map);
        } else {
            hand_stack.decrement_unless_creative(gamemode, 1);
            inventory.set_stack_in_hand(hand, hand_stack.clone());
            player.sync_hand_slot(slot_index, hand_stack);
            let mut stack_to_give = filled_map;
            let was_added = inventory.insert_stack_anywhere(&mut stack_to_give);
            if !was_added && !stack_to_give.is_empty() {
                player
                    .world()
                    .drop_stack(&pos.to_block_pos(), stack_to_give);
            }
        }
        player.increment_stat(StatisticCategory::Used, i32::from(item.id), 1);
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub struct FilledMapItem;

impl ItemMetadata for FilledMapItem {
    fn ids() -> Box<[u16]> {
        tag::Item::MINECRAFT_CLONABLE_MAPS.built_in_ids().into()
    }
}

impl ItemBehaviour for FilledMapItem {
    fn use_on_block(
        &self,
        item: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        _face: BlockDirection,
        _cursor_pos: Vector3<f32>,
        block: &Block,
        server: &Server,
    ) -> BlockActionResult {
        if !block.has_tag(&tag::Block::MINECRAFT_BANNERS) {
            return BlockActionResult::Pass;
        }
        if let Some(map_id) = item.get_data_component::<MapIdImpl>()
            && let Some(map) = server.map_manager.get_map(map_id.id)
            && !map
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .toggle_banner(&player.world(), location, map_id.id)
        {
            return BlockActionResult::Fail;
        }
        player.increment_stat(StatisticCategory::Used, i32::from(item.item.id), 1);
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
