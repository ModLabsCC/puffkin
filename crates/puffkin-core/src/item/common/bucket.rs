//! Filling buckets.

use crate::entity::player::Player;
use puffkin_data::{item::Item, item_stack::ItemStack};
use puffkin_util::GameMode;

pub fn give_filled_bucket_stack(
    stack: &mut ItemStack,
    player: &Player,
    filled: ItemStack,
    limit_creative_stack_size: bool,
) {
    player.trigger_advancement(
        crate::entity::player::advancement::trigger::AdvancementTrigger::FilledBucket {
            item_id: filled.item.registry_key.to_string(),
        },
    );
    create_filled_result(stack, player, filled, limit_creative_stack_size);
}

pub fn create_filled_result(
    stack: &mut ItemStack,
    player: &Player,
    mut filled: ItemStack,
    limit_creative_stack_size: bool,
) {
    if limit_creative_stack_size && player.gamemode.load() == GameMode::Creative {
        let has_item = {
            let inv = player
                .inventory
                .main_inventory
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inv.iter().any(|s| s.are_equal(&filled))
        };
        if has_item {
            return;
        }
        if player.inventory.insert_stack_anywhere(&mut filled) {
            player.sync_inventory_to_client();
        }
    } else if stack.item_count == 1 && player.gamemode.load() != GameMode::Creative {
        *stack = filled;
    } else {
        stack.decrement_unless_creative(player.gamemode.load(), 1);
        let was_added = player.inventory.insert_stack_anywhere(&mut filled);
        if was_added {
            player.sync_inventory_to_client();
        }
        if !was_added && !filled.is_empty() {
            player
                .world()
                .drop_stack(&player.position().to_block_pos(), filled);
        }
    }
}

pub fn give_filled_mob_bucket(stack: &mut ItemStack, player: &Player, bucket: ItemStack) {
    give_filled_bucket_stack(stack, player, bucket, false);
}

pub fn fill_bucket_stack(stack: &mut ItemStack, player: &Player, item: &'static Item) {
    give_filled_bucket_stack(stack, player, ItemStack::new(1, item), true);
}
