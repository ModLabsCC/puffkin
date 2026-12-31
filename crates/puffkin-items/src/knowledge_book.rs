use std::any::Any;

use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::entity::player::Player;
use puffkin_core::item::{ItemBehaviour, ItemMetadata};
use puffkin_data::data_component_impl::{CustomDataImpl, RecipesImpl};
use puffkin_data::item::Item;
use puffkin_data::statistic::StatisticCategory;
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::codec::recipe::DynamicRecipe;
use puffkin_protocol::java::client::play::{CRecipeBookGive, added_display_ids};
use puffkin_util::Hand;

pub struct KnowledgeBookItem;
pub struct DiscFragmentItem;

impl ItemMetadata for KnowledgeBookItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::KNOWLEDGE_BOOK.id])
    }
}

fn dynamic_recipe_id(recipe: &DynamicRecipe) -> &str {
    recipe.recipe_id().unwrap_or_else(|| match recipe {
        DynamicRecipe::Crafting(
            puffkin_protocol::codec::recipe::OwnedCraftingRecipe::Shaped { result, .. }
            | puffkin_protocol::codec::recipe::OwnedCraftingRecipe::Shapeless { result, .. },
        ) => &result.item_id,
        _ => "",
    })
}

impl ItemBehaviour for KnowledgeBookItem {
    fn normal_use(&self, item: &Item, player: &Player) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.normal_use_with_hand(item, player, yaw, pitch, Hand::Right)
    }

    fn normal_use_with_hand(
        &self,
        _item: &Item,
        player: &Player,
        _yaw: f32,
        _pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let mut held = player.inventory().get_stack_in_hand(hand);
        if held.is_empty() || !held.item.works_like(&Item::KNOWLEDGE_BOOK) {
            return BlockActionResult::Pass;
        }

        let mut recipe_ids: Vec<String> = held
            .get_data_component::<RecipesImpl>()
            .map(|r| r.recipes.iter().map(ToString::to_string).collect())
            .unwrap_or_default();

        if recipe_ids.is_empty()
            && let Some(custom) = held.get_data_component::<CustomDataImpl>()
            && let Some(list) = custom
                .data
                .get_list("Recipes")
                .or_else(|| custom.data.get_list("recipes"))
        {
            for tag in list {
                if let NbtTag::String(s) = tag {
                    recipe_ids.push(s.to_string());
                }
            }
        }

        held.decrement_unless_creative(player.gamemode.load(), 1);
        player.inventory().set_stack_in_hand(hand, held.clone());
        let slot_index = match hand {
            Hand::Right => player.inventory().get_selected_slot() as usize,
            Hand::Left => PlayerInventory::OFF_HAND_SLOT,
        };
        player.sync_hand_slot(slot_index, held);

        if recipe_ids.is_empty() {
            return BlockActionResult::Fail;
        }

        let Some(server) = player.world().server.upgrade() else {
            return BlockActionResult::Fail;
        };
        let all_recipes = server.recipe_manager.recipes();
        let mut given = Vec::with_capacity(recipe_ids.len());

        for recipe_id in &recipe_ids {
            let stripped_target = recipe_id.strip_prefix("minecraft:").unwrap_or(recipe_id);
            if let Some(found) = all_recipes.added.iter().find(|r| {
                let id = dynamic_recipe_id(r);
                id == recipe_id || id.strip_prefix("minecraft:").unwrap_or(id) == stripped_target
            }) {
                given.push(found);
            } else {
                tracing::error!("Invalid recipe: {recipe_id}");
                return BlockActionResult::Fail;
            }
        }

        let display_ids = added_display_ids(&all_recipes.added, |recipe| {
            given.iter().any(|given| std::ptr::eq(*given, recipe))
        });
        if !display_ids.is_empty() {
            player.try_send_client_packet(&CRecipeBookGive::new(&all_recipes, &display_ids));
        }
        player.increment_stat(
            StatisticCategory::Used,
            i32::from(Item::KNOWLEDGE_BOOK.id),
            1,
        );
        BlockActionResult::Success
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl ItemMetadata for DiscFragmentItem {
    fn ids() -> Box<[u16]> {
        Box::new([Item::DISC_FRAGMENT_5.id])
    }
}

impl ItemBehaviour for DiscFragmentItem {
    fn as_any(&self) -> &dyn Any {
        self
    }
}
