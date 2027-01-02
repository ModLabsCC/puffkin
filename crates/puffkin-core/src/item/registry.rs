use crate::block::BlockPlaceContext;
use crate::block::placement::PlacementTarget;
use crate::block::registry::BlockActionResult;
use crate::entity::EntityBase;
use crate::entity::mob::equipment::equip_on_target;
use crate::entity::player::Player;
use crate::server::Server;
use crate::world::{World, areas::rule};
use puffkin_data::Block;
use puffkin_data::BlockDirection;
use puffkin_data::data_component_impl::{InstrumentImpl, KineticWeaponImpl, RecipesImpl};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_util::Hand;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use rustc_hash::FxHashMap;
use std::sync::Arc;

use super::{ItemBehaviour, ItemMetadata, SignApplicator};

#[must_use]
pub const fn should_try_block_placement(result: &BlockActionResult) -> bool {
    matches!(result, BlockActionResult::Pass)
}

// Shelves handle the click themselves. Only a successful item fallback counts as use.
#[must_use]
pub fn should_defer_use_on_stat(target: &Block) -> bool {
    use puffkin_data::tag::{self, Taggable};
    target.works_like(&Block::CHISELED_BOOKSHELF)
        || target.works_like(&Block::VAULT)
        || target.has_tag(&tag::Block::MINECRAFT_WOODEN_SHELVES)
}

#[derive(Default)]
pub struct ItemRegistry {
    items: FxHashMap<u16, Arc<dyn ItemBehaviour>>,
}

impl ItemRegistry {
    pub fn register<T: ItemBehaviour + ItemMetadata + 'static>(&mut self, item: T) {
        let val = Arc::new(item);
        self.items.reserve(T::ids().len());
        for i in T::ids() {
            self.items.insert(i, val.clone());
        }
    }

    #[must_use]
    pub fn sign_applicator(&self, item: &Item) -> Option<&dyn SignApplicator> {
        self.get_puffkin_item(item.id)?.as_sign_applicator()
    }

    // Sign applicators award ITEM_USED only after changing the sign.
    pub(crate) fn should_record_use_on(
        &self,
        item: &Item,
        target: impl FnOnce() -> &'static Block,
    ) -> bool {
        use puffkin_data::tag::{self, Taggable};
        self.sign_applicator(item).is_none() || !target().has_tag(&tag::Block::MINECRAFT_ALL_SIGNS)
    }

    pub fn on_use(&self, stack: &ItemStack, player: &Player, hand: Hand) -> BlockActionResult {
        let (yaw, pitch) = player.rotation();
        self.on_use_with_rotation(stack, player, yaw, pitch, hand)
    }

    pub fn on_use_with_rotation(
        &self,
        stack: &ItemStack,
        player: &Player,
        yaw: f32,
        pitch: f32,
        hand: Hand,
    ) -> BlockActionResult {
        let item = stack.item;
        let cooldown = stack.get_use_cooldown();
        let cooldown_group = cooldown
            .and_then(|c| c.cooldown_group.clone())
            .unwrap_or_else(|| item.registry_key.to_string());

        if player.is_on_cooldown(&cooldown_group) {
            return BlockActionResult::Pass;
        }

        let result = self
            .get_puffkin_item(item.id)
            .or_else(|| self.behaviour_of_components(stack))
            .map_or(BlockActionResult::Pass, |behaviour| {
                behaviour.normal_use_with_hand(item, player, yaw, pitch, hand)
            });

        if let Some(cooldown) = cooldown
            && self.get_use_duration(item.id).is_none()
            && stack.get_max_use_time() == 0
        {
            player.start_cooldown(cooldown_group, (cooldown.seconds * 20.0) as i32);
        }
        result
    }

    fn behaviour_of_components(&self, stack: &ItemStack) -> Option<&Arc<dyn ItemBehaviour>> {
        let item = if stack.get_data_component::<KineticWeaponImpl>().is_some() {
            Item::IRON_SPEAR
        } else if stack.get_data_component::<InstrumentImpl>().is_some() {
            Item::GOAT_HORN
        } else if stack.get_data_component::<RecipesImpl>().is_some() {
            Item::KNOWLEDGE_BOOK
        } else {
            return None;
        };
        self.get_puffkin_item(item.id)
    }

    /// The behaviour of the tool that a `minecraft:block_transformer` component names.
    fn behaviour_of_transformer(&self, transformer: &str) -> Option<&Arc<dyn ItemBehaviour>> {
        let item = match transformer
            .strip_prefix("minecraft:")
            .unwrap_or(transformer)
        {
            "axe" => Item::IRON_AXE,
            "hoe" => Item::IRON_HOE,
            "shovel" => Item::IRON_SHOVEL,
            _ => return None,
        };
        self.get_puffkin_item(item.id)
    }

    pub fn on_stopped_using(&self, stack: &ItemStack, player: &Player) {
        if let Some(behaviour) = self.get_puffkin_item(stack.item.id) {
            behaviour.on_stopped_using(stack, player);
        }
    }

    pub fn on_spear_jab(&self, stack: &ItemStack, player: &Player) {
        if let Some(behaviour) = self.get_puffkin_item(stack.item.id) {
            behaviour.on_spear_jab(stack, player);
        } else if stack
            .get_data_component::<puffkin_data::data_component_impl::PiercingWeaponImpl>()
            .is_some()
            && let Some(spear) = self.get_puffkin_item(Item::IRON_SPEAR.id)
        {
            spear.on_spear_jab(stack, player);
        }
    }

    pub fn on_use_tick(
        &self,
        stack: &ItemStack,
        user: &dyn crate::entity::EntityBase,
        remaining_use_ticks: i32,
    ) {
        if let Some(behaviour) = self.get_puffkin_item(stack.item.id) {
            behaviour.on_use_tick(stack, user, remaining_use_ticks);
        } else if stack
            .get_data_component::<puffkin_data::data_component_impl::KineticWeaponImpl>()
            .is_some()
            && let Some(spear) = self.get_puffkin_item(Item::IRON_SPEAR.id)
        {
            spear.on_use_tick(stack, user, remaining_use_ticks);
        }
    }

    /// Returns the item's use duration in ticks, as defined by its registered behaviour.
    /// Returns `None` if the item has no registered behaviour or its duration is 0.
    #[must_use]
    pub fn get_use_duration(&self, item_id: u16) -> Option<i32> {
        self.get_puffkin_item(item_id)
            .map(|b| b.get_use_duration())
            .filter(|&d| d > 0)
    }

    #[expect(clippy::too_many_arguments)]
    pub fn use_on_block(
        &self,
        stack: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        cursor_pos: Vector3<f32>,
        block: &Block,
        server: &Server,
    ) -> BlockActionResult {
        self.use_on_block_with_hand(
            stack,
            player,
            location,
            face,
            cursor_pos,
            block,
            server,
            Hand::Right,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub(crate) fn use_on_block_with_hand(
        &self,
        stack: &mut ItemStack,
        player: &Player,
        location: BlockPos,
        face: BlockDirection,
        cursor_pos: Vector3<f32>,
        block: &Block,
        server: &Server,
        hand: Hand,
    ) -> BlockActionResult {
        let cooldown = stack.get_use_cooldown().cloned();
        let cooldown_group = cooldown
            .as_ref()
            .and_then(|c| c.cooldown_group.clone())
            .unwrap_or_else(|| stack.item.registry_key.to_string());

        if player.is_on_cooldown(&cooldown_group) {
            return BlockActionResult::Pass;
        }
        // A block is checked where it is placed
        let may_build =
            |position: BlockPos| player.areas_allow(rule::BUILD, position.to_centered_f64());
        if Block::from_item(stack.item).is_none()
            && !(may_build(location) && may_build(location.offset(face.to_offset())))
        {
            return BlockActionResult::Fail;
        }

        let result = if let Some(puffkin_item) = self.get_puffkin_item(stack.item.id) {
            puffkin_item.use_on_block_with_hand(
                stack, player, location, face, cursor_pos, block, server, hand,
            )
        } else if let Some(tool) = stack
            .get_data_component::<puffkin_data::data_component_impl::BlockTransformerImpl>()
            .and_then(|component| self.behaviour_of_transformer(&component.transformer))
        {
            tool.use_on_block(stack, player, location, face, cursor_pos, block, server)
        } else {
            BlockActionResult::Pass
        };

        if matches!(
            result,
            BlockActionResult::Success | BlockActionResult::SuccessServer
        ) && let Some(cooldown) = cooldown
        {
            player.start_cooldown(cooldown_group, (cooldown.seconds * 20.0) as i32);
        }

        result
    }

    pub fn use_on_entity(
        &self,
        stack: &mut ItemStack,
        player: &Player,
        entity: Arc<dyn EntityBase>,
    ) -> bool {
        if let Some(mob) = entity.get_mob()
            && equip_on_target(mob, player, stack)
        {
            return true;
        }

        let puffkin_item = self.get_puffkin_item(stack.item.id);
        if let Some(puffkin_item) = puffkin_item {
            return puffkin_item.use_on_entity(stack, player, entity);
        }
        false
    }

    pub fn can_mine(&self, item: &Item, player: &Player) -> bool {
        let puffkin_block = self.get_puffkin_item(item.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.can_mine(player);
        }
        true
    }

    pub fn update_placement_context(
        &self,
        item_id: u16,
        world: &World,
        player: &Player,
        place_context: &BlockPlaceContext,
        target: PlacementTarget,
    ) -> Option<PlacementTarget> {
        match self.get_puffkin_item(item_id) {
            Some(puffkin_item) => {
                puffkin_item.update_placement_context(world, player, place_context, target)
            }
            None => Some(target),
        }
    }

    #[must_use]
    pub fn must_survive(&self, item_id: u16) -> bool {
        self.get_puffkin_item(item_id)
            .is_none_or(|puffkin_item| puffkin_item.must_survive())
    }

    #[must_use]
    pub fn get_puffkin_item(&self, item: u16) -> Option<&Arc<dyn ItemBehaviour>> {
        let item = if item < Item::BUILT_IN_COUNT {
            item
        } else {
            Item::from_id(item)?.base().id
        };
        self.items.get(&item)
    }
}

#[cfg(test)]
mod tests {
    use super::should_try_block_placement;
    use crate::block::registry::BlockActionResult;

    #[test]
    fn block_placement_only_follows_pass() {
        assert!(should_try_block_placement(&BlockActionResult::Pass));

        for result in [
            BlockActionResult::Success,
            BlockActionResult::SuccessServer,
            BlockActionResult::Consume,
            BlockActionResult::Fail,
            BlockActionResult::PassToDefaultBlockAction,
        ] {
            assert!(!should_try_block_placement(&result));
        }
    }
}
