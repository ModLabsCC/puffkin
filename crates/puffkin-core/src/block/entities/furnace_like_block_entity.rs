use std::collections::HashMap;

use puffkin_data::{BlockId, item_stack::ItemStack};

use crate::block::entities::{BlockEntity, PropertyDelegate};
use crate::server::recipe::Cooking;
use crate::world::World;
pub use puffkin_inventory::ExperienceContainer;
use puffkin_inventory::{Clearable, Inventory};
use puffkin_util::random::RandomSource;

/// Vanilla `AbstractFurnaceBlockEntity.getTotalCookTime` of an item without a recipe.
pub const DEFAULT_COOKING_TIME: u16 = 200;

/// Vanilla only knows the recipes that were used, not an amount.
pub(crate) const SET_EXPERIENCE: &str = "puffkin:stored_experience";

/// `FurnaceLikeProperties::handles_block_id` also matches `REDSTONE_WALL_TORCH`, which shares the
/// same `lit`+`facing` property layout as the cooking blocks - so it can't be used to guard
/// against a furnace/blast furnace/smoker entity outliving its block.
pub(crate) const fn is_cooking_block(id: BlockId) -> bool {
    matches!(
        id,
        BlockId::FURNACE | BlockId::BLAST_FURNACE | BlockId::SMOKER
    )
}

/// The experience for each of the recipes, times how often it was used.
pub(crate) fn rewards(
    world: Option<&World>,
    recipes: &HashMap<String, u32>,
) -> impl Iterator<Item = f32> {
    recipes
        .iter()
        .filter_map(move |(id, count)| Some(Cooking::experience(world, id)? * *count as f32))
}

/// Trait for extracting smelting experience from cooking block entities.
pub trait CookingBlockEntityBase:
    Sync + Send + Inventory + PropertyDelegate + BlockEntity + Clearable
{
    fn get_cooking_time_spent(&self) -> u16;
    fn get_cooking_total_time(&self) -> u16;
    fn get_lit_time_remaining(&self) -> u16;
    fn get_lit_total_time(&self) -> u16;

    /// Track that a recipe was used (for XP calculation on extraction)
    /// Uses the result item ID as the recipe identifier
    fn add_recipe_used(&self, recipe: &Cooking);
    /// Extract and reset accumulated experience, returning the total as an integer
    /// Calculates XP from tracked recipes and clears the `recipes_used` map
    fn extract_experience_from_recipes(&self, random: &RandomSource) -> i32;

    fn get_input_item(&self) -> ItemStack;
    fn get_fuel_item(&self) -> ItemStack;
    fn get_output_item(&self) -> ItemStack;

    fn set_cooking_time_spent(&self, spent_time: u16);
    fn set_cooking_total_time(&self, total_time: u16);
    fn set_lit_time_remaining(&self, remaining_time: u16);
    fn set_lit_total_time(&self, total_time: u16);

    fn is_burning(&self) -> bool;
    /// What the recipes used so far are worth, plus what a plugin has set.
    fn stored_experience(&self) -> f32;
    fn set_stored_experience(&self, experience: f32);
    fn can_accept_recipe_output(&self, recipe: Option<&Cooking>, max_count: u8) -> bool;
    fn craft_recipe(&self, recipe: Option<&Cooking>) -> bool;
}

#[macro_export]
macro_rules! impl_cooking_block_entity_base {
    ($struct_name:ty) => {
        impl CookingBlockEntityBase for $struct_name {
            fn get_cooking_time_spent(&self) -> u16 {
                self.cooking_time_spent.load(Ordering::Relaxed)
            }

            fn get_cooking_total_time(&self) -> u16 {
                self.cooking_total_time.load(Ordering::Relaxed)
            }

            fn get_lit_time_remaining(&self) -> u16 {
                self.lit_time_remaining.load(Ordering::Relaxed)
            }

            fn get_lit_total_time(&self) -> u16 {
                self.lit_total_time.load(Ordering::Relaxed)
            }

            fn get_input_item(&self) -> ItemStack {
                let items = self
                    .items
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                items[0].clone()
            }

            fn get_fuel_item(&self) -> ItemStack {
                let items = self
                    .items
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                items[1].clone()
            }

            fn get_output_item(&self) -> ItemStack {
                let items = self
                    .items
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                items[2].clone()
            }

            fn set_cooking_time_spent(&self, spent_time: u16) {
                self.cooking_time_spent.store(spent_time, Ordering::Relaxed);
            }

            fn set_cooking_total_time(&self, total_time: u16) {
                self.cooking_total_time.store(total_time, Ordering::Relaxed);
            }

            fn set_lit_time_remaining(&self, remaining_time: u16) {
                self.lit_time_remaining
                    .store(remaining_time, Ordering::Relaxed);
            }

            fn set_lit_total_time(&self, total_time: u16) {
                self.lit_total_time.store(total_time, Ordering::Relaxed);
            }

            fn is_burning(&self) -> bool {
                self.get_lit_time_remaining() > 0
            }

            fn add_recipe_used(&self, recipe: &$crate::server::recipe::Cooking) {
                // Track recipe usage by recipe ID for XP calculation
                let recipe_id = recipe.id().to_owned();
                let mut recipes = self
                    .recipes_used
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *recipes.entry(recipe_id).or_insert(0) += 1;
            }

            fn extract_experience_from_recipes(
                &self,
                random: &puffkin_util::random::RandomSource,
            ) -> i32 {
                let recipes = std::mem::take(
                    &mut *self
                        .recipes_used
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                );
                let set = f32::from_bits(self.set_experience_bits.swap(0, Ordering::Relaxed));
                let world = self.world();
                // Vanilla `createExperience`: the fraction left over per recipe is the chance of one
                // more point.
                $crate::block::entities::furnace_like_block_entity::rewards(
                    world.as_deref(),
                    &recipes,
                )
                .chain((set > 0.0).then_some(set))
                .map(|reward| {
                    let fraction = reward.fract();
                    let extra = fraction != 0.0 && random.next_f32() < fraction;
                    reward as i32 + i32::from(extra)
                })
                .fold(0, i32::saturating_add)
            }

            fn stored_experience(&self) -> f32 {
                let world = self.world();
                let recipes = self
                    .recipes_used
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let used: f32 = $crate::block::entities::furnace_like_block_entity::rewards(
                    world.as_deref(),
                    &recipes,
                )
                .sum();
                used + f32::from_bits(self.set_experience_bits.load(Ordering::Relaxed))
            }

            fn set_stored_experience(&self, experience: f32) {
                let mut recipes = self
                    .recipes_used
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                recipes.clear();
                self.set_experience_bits
                    .store(experience.max(0.0).to_bits(), Ordering::Relaxed);
                self.changes.mark_unsaved();
            }

            fn can_accept_recipe_output(
                &self,
                recipe: Option<&$crate::server::recipe::Cooking>,
                max_count: u8,
            ) -> bool {
                let Some(result) = recipe.map($crate::server::recipe::Cooking::result) else {
                    return false;
                };
                let Ok(items) = self.items.try_read() else {
                    return false;
                };
                let output = &items[2];
                if items[0].is_empty() || result.is_empty() {
                    return false;
                }
                output.is_empty()
                    || output.are_items_and_components_equal(&result)
                        && output.item_count + result.item_count
                            <= max_count.min(output.get_max_stack_size())
            }
            fn craft_recipe(&self, recipe: Option<&$crate::server::recipe::Cooking>) -> bool {
                let can_accept_output =
                    self.can_accept_recipe_output(recipe, self.get_max_count_per_stack());
                if let Some(recipe) = recipe {
                    if can_accept_output {
                        let Ok(mut items) = self.items.try_write() else {
                            return false;
                        };
                        let result = recipe.result();
                        if items[2].is_empty() {
                            items[2] = result;
                        } else {
                            items[2].increment(result.item_count);
                        }

                        // Track recipe usage for XP calculation (vanilla RecipesUsed format)
                        self.add_recipe_used(recipe);

                        if items[0].item.id == puffkin_data::item::Item::WET_SPONGE.id
                            && !items[1].is_empty()
                            && items[1].item.id == puffkin_data::item::Item::BUCKET.id
                        {
                            items[1] = ItemStack::new(1, &puffkin_data::item::Item::WATER_BUCKET);
                        }

                        items[0].decrement(1);
                        return true;
                    }
                }

                false
            }
        }
    };
}

#[macro_export]
macro_rules! impl_property_delegate_for_cooking {
    ($struct_name:ty) => {
        impl $crate::block::entities::PropertyDelegate for $struct_name {
            fn get_property(&self, index: i32) -> i32 {
                match index {
                    0 => self.get_lit_time_remaining() as i32,
                    1 => self.get_lit_total_time() as i32,
                    2 => self.get_cooking_time_spent() as i32,
                    3 => self.get_cooking_total_time() as i32,
                    _ => 0,
                }
            }

            fn set_property(&self, index: i32, value: i32) {
                let value = value as u16;
                match index {
                    0 => self.set_lit_time_remaining(value),
                    1 => self.set_lit_total_time(value),
                    2 => self.set_cooking_time_spent(value),
                    3 => self.set_cooking_total_time(value),
                    _ => {}
                }
            }

            fn get_properties_size(&self) -> i32 {
                4
            }
        }
    };
}

#[macro_export]
macro_rules! impl_clearable_for_cooking {
    ($struct_name:ty) => {
        impl puffkin_inventory::Clearable for $struct_name {
            fn clear(&self) {
                let mut items = self
                    .items
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                items.fill_with(|| ItemStack::EMPTY.clone());
                self.mark_dirty();
            }
        }
    };
}

#[macro_export]
macro_rules! impl_experience_container_for_cooking {
    ($struct_name:ty, $recipe_kind:expr) => {
        impl $crate::block::entities::furnace_like_block_entity::ExperienceContainer
            for $struct_name
        {
            fn has_recipe(&self, item: &puffkin_data::item::Item) -> bool {
                let world = self.world();
                $crate::server::recipe::Cooking::find(world.as_deref(), item, $recipe_kind)
                    .is_some()
            }

            fn extract_experience(&self, random: &puffkin_util::random::RandomSource) -> i32 {
                // Delegate to the CookingBlockEntityBase method
                self.extract_experience_from_recipes(random)
            }
        }
    };
}

#[macro_export]
macro_rules! impl_inventory_for_cooking {
    ($struct_name:ty, $recipe_kind:expr) => {
        impl puffkin_inventory::Inventory for $struct_name {
            fn size(&self) -> usize {
                Self::INVENTORY_SIZE
            }

            fn is_empty(&self) -> bool {
                let items = self
                    .items
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                items.iter().all(|s| s.is_empty())
            }

            fn get_stack(&self, slot: usize) -> ItemStack {
                let items = self
                    .items
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                items[slot].clone()
            }

            fn remove_stack(&self, slot: usize) -> ItemStack {
                let mut items = self
                    .items
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let removed = std::mem::replace(&mut items[slot], ItemStack::EMPTY.clone());
                self.mark_dirty();
                removed
            }

            fn remove_stack_specific(&self, slot: usize, amount: u8) -> ItemStack {
                let mut items = self
                    .items
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let res = if !items[slot].is_empty() && amount > 0 {
                    items[slot].split(amount)
                } else {
                    ItemStack::EMPTY.clone()
                };
                self.mark_dirty();
                res
            }

            fn set_stack(&self, slot: usize, stack: ItemStack) {
                let mut items = self
                    .items
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let is_same_item = !stack.is_empty()
                    && ItemStack::are_items_and_components_equal(&items[slot], &stack);

                items[slot] = stack.clone();
                self.on_stack_set(slot, is_same_item, &stack);

                // Always consider the inventory changed when setting a stack
                self.mark_dirty();
            }

            fn update_stack(
                &self,
                slot: usize,
                update: &mut dyn FnMut(&mut ItemStack) -> bool,
            ) -> bool {
                let mut items = self
                    .items
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(stack) = items.get_mut(slot) else {
                    return false;
                };
                let old = (slot == 0).then(|| stack.clone());
                if !update(stack) {
                    return false;
                }
                let is_same_item = old.is_some_and(|old| {
                    !stack.is_empty() && ItemStack::are_items_and_components_equal(&old, stack)
                });
                self.on_stack_set(slot, is_same_item, stack);
                true
            }

            fn mark_dirty(&self) {
                self.changes.mark_changed();
            }

            fn change_count(&self) -> Option<u32> {
                Some(self.changes.count())
            }

            fn is_valid_slot_for(&self, slot: usize, stack: &ItemStack) -> bool {
                match slot {
                    2 => false,
                    1 => stack
                        .get_data_component::<puffkin_data::data_component_impl::CookingFuelImpl>()
                        .is_some()
                        || (stack.item.id == puffkin_data::item::Item::BUCKET.id
                            && self.get_stack(1).item.id != puffkin_data::item::Item::BUCKET.id),
                    _ => slot < Self::INVENTORY_SIZE,
                }
            }

            fn is_sided(&self) -> bool {
                true
            }

            fn get_slots_for_face(
                &self,
                direction: puffkin_data::BlockDirection,
            ) -> &'static [usize] {
                match direction {
                    puffkin_data::BlockDirection::Down => &[2, 1],
                    puffkin_data::BlockDirection::Up => &[0],
                    _ => &[1],
                }
            }

            fn can_take_item_through_face(
                &self,
                slot: usize,
                stack: &ItemStack,
                direction: puffkin_data::BlockDirection,
            ) -> bool {
                use puffkin_data::tag::Taggable;
                if direction == puffkin_data::BlockDirection::Down && slot == 1 {
                    stack
                        .item
                        .has_tag(&puffkin_data::tag::Item::MINECRAFT_FURNACE_FUEL_BOTTOM_TAKEABLE)
                } else {
                    true
                }
            }

            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }

        impl $struct_name {
            /// Vanilla `AbstractFurnaceBlockEntity.setItem`: a different input item restarts cooking.
            fn on_stack_set(&self, slot: usize, is_same_item: bool, stack: &ItemStack) {
                if slot == 0 && !is_same_item {
                    let recipe = $crate::server::recipe::Cooking::find(
                        self.world().as_deref(),
                        stack.item,
                        $recipe_kind,
                    );
                    self.set_cooking_total_time(recipe.map_or(
                        $crate::block::entities::furnace_like_block_entity::DEFAULT_COOKING_TIME,
                        |recipe| self.total_cook_time(&recipe),
                    ));
                    self.set_cooking_time_spent(0);
                }
            }
        }
    };
}

#[macro_export]
macro_rules! impl_block_entity_for_cooking {
    ($struct_name:ty,$recipe_kind:expr) => {
        impl $struct_name {
            fn world(&self) -> Option<Arc<$crate::world::World>> {
                self.world.get()?.upgrade()
            }

            /// Vanilla `AbstractFurnaceBlockEntity.getTotalCookTime`.
            fn total_cook_time(&self, recipe: &$crate::server::recipe::Cooking) -> u16 {
                let speed = f32::from_bits(self.speed_multiplier_bits.load(Ordering::Relaxed));
                if speed > 0.0 {
                    (recipe.time() as f32 / speed).ceil() as u16
                } else {
                    recipe.time() as u16
                }
            }

            /// Stores the speed of newly lit fuel and keeps the relative cooking progress.
            fn apply_fuel_speed(
                &self,
                speed: f32,
                recipe: &$crate::server::recipe::Cooking,
            ) {
                let spent = self.get_cooking_time_spent();
                let total = self.get_cooking_total_time();
                // A `FurnaceStartSmeltEvent` handler can set its own total, which has to survive.
                let is_recipe_time = total == self.total_cook_time(recipe);
                self.speed_multiplier_bits
                    .store(speed.to_bits(), Ordering::Relaxed);
                if is_recipe_time && spent < total {
                    let progress = f32::from(spent) / f32::from(total);
                    let new_total = self.total_cook_time(recipe);
                    self.set_cooking_total_time(new_total);
                    self.set_cooking_time_spent((progress * f32::from(new_total)).ceil() as u16);
                }
            }

            /// Sets the block to lit while the fuel burns.
            fn show_burning(&self, world: &Arc<$crate::world::World>) {
                loop {
                    let lit = self.is_burning();
                    let (block, state) = world.get_block_and_state(&self.position);
                    if !$crate::block::entities::furnace_like_block_entity::is_cooking_block(
                        block.id,
                    ) {
                        return;
                    }
                    let mut props =
                        puffkin_data::block_properties::FurnaceLikeProperties::from_state_id(
                            state.id,
                        );
                    props.lit = lit;
                    world.set_block_state(
                        &self.position,
                        props.to_state_id(block),
                        $crate::world::BlockFlags::NOTIFY_ALL,
                    );
                    // A plugin and the tick can do this at the same time.
                    if self.is_burning() == lit {
                        return;
                    }
                }
            }

            /// Bukkit `Furnace.setBurnTime`: also lights the block or puts it out.
            pub fn change_burn_time(&self, ticks: u16) {
                self.set_lit_time_remaining(ticks);
                if let Some(world) = self.world() {
                    self.show_burning(&world);
                }
            }

            /// The recipe for the item that cooks or waits for fuel.
            #[must_use]
            pub fn current_recipe(&self) -> Option<$crate::server::recipe::Cooking> {
                let input = self.get_input_item();
                if input.is_empty() {
                    return None;
                }
                $crate::server::recipe::Cooking::find(
                    self.world().as_deref(),
                    input.item,
                    $recipe_kind,
                )
            }

            fn cooking_timers(&self) -> [(&'static str, i32); 4] {
                [
                    ("cooking_total_time", self.get_cooking_total_time().into()),
                    ("cooking_time_spent", self.get_cooking_time_spent().into()),
                    ("lit_total_time", self.get_lit_total_time().into()),
                    ("lit_time_remaining", self.get_lit_time_remaining().into()),
                ]
            }

            /// Vanilla `RECIPES_USED_CODEC`: how often each recipe was used.
            fn recipes_used_nbt(&self) -> puffkin_nbt::compound::NbtCompound {
                let mut nbt = puffkin_nbt::compound::NbtCompound::new();
                for (recipe_id, count) in self
                    .recipes_used
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter()
                {
                    nbt.put_int(recipe_id, *count as i32);
                }
                nbt
            }

            pub(crate) fn cooking_timers_changed(
                &self,
                saved: &puffkin_nbt::compound::NbtCompound,
            ) -> bool {
                self.cooking_timers()
                    .into_iter()
                    .any(|(name, value)| saved.get_numeric_int(name).unwrap_or(0) != value)
            }
        }

        impl $crate::block::entities::BlockEntity for $struct_name {
            fn has_unsaved_changes(&self, saved: &puffkin_nbt::compound::NbtCompound) -> bool {
                self.is_dirty() || self.cooking_timers_changed(saved)
            }

            fn is_ticking(&self) -> bool {
                true
            }

            fn has_work(&self) -> bool {
                self.is_burning()
                    || self.get_cooking_time_spent() > 0
                    || self
                        .items
                        .try_read()
                        .is_ok_and(|items| !items[0].is_empty() && !items[1].is_empty())
            }

            #[expect(clippy::too_many_lines)]
            fn tick(
                &self,
                world: &Arc<$crate::world::World>,
            ) {
                let is_burning = self.is_burning();
                let mut is_dirty = false;
                // A plugin can put it out at any time.
                let _ = self.lit_time_remaining.try_update(
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                    |remaining| remaining.checked_sub(1),
                );

                let (top_item, bottom_item) = if let Ok(items_guard) = self.items.try_read() {
                    (items_guard[0].clone(), items_guard[1].clone())
                } else {
                    return;
                };

                let is_top_items_empty = top_item.is_empty();

                let furnace_recipe = $crate::server::recipe::Cooking::find(
                    Some(world),
                    top_item.item,
                    $recipe_kind,
                );
                let furnace_recipe = furnace_recipe.as_ref();

                let can_accept_output = self
                    .can_accept_recipe_output(furnace_recipe, self.get_max_count_per_stack());

                let bottom_items_is_empty = bottom_item.is_empty();
                if self.is_burning() || !bottom_items_is_empty && !is_top_items_empty {
                    if !self.is_burning() && can_accept_output {
                        let is_fast = matches!(
                            $recipe_kind,
                            CookingRecipeKind::Blasting | CookingRecipeKind::Smoking
                        );
                        let fuel_component = bottom_item
                            .get_data_component::<puffkin_data::data_component_impl::CookingFuelImpl>();
                        let adjusted_fuel_ticks = fuel_component
                            .map_or(0, |fuel| fuel.get_burn_ticks(is_fast));

                        let mut burn_ticks = adjusted_fuel_ticks;
                        let mut burn_cancelled = false;
                        if let Some(server) = world.server.upgrade() {
                            let mut burn_event = $crate::plugin::api::events::inventory::furnace_burn::FurnaceBurnEvent::new(
                                self.position,
                                bottom_item.item.registry_key.to_string(),
                                adjusted_fuel_ticks as u32,
                            );
                            burn_event = server.plugin_manager.fire_blocking(&server, burn_event);
                            if burn_event.cancelled {
                                burn_cancelled = true;
                            } else {
                                burn_ticks = burn_event.burn_time as u16;
                            }
                        }
                        if !burn_cancelled {
                            self.set_lit_time_remaining(burn_ticks);
                            self.set_lit_total_time(burn_ticks);
                            if let Some(recipe) = furnace_recipe {
                                let speed = fuel_component
                                    .map_or(1.0, |fuel| fuel.get_speed_multiplier(is_fast));
                                self.apply_fuel_speed(speed, recipe);
                            }

                            if self.is_burning() {
                                is_dirty = true;
                                if let Ok(mut items_guard) = self.items.try_write() {
                                    if !items_guard[1].is_empty() {
                                        let remainder = items_guard[1].item.crafting_remainder;
                                        items_guard[1].decrement(1);
                                        if let Some(remainder_item) = remainder
                                        {
                                            let remainder_stack = ItemStack::new(1, remainder_item);
                                            if items_guard[1].is_empty() {
                                                items_guard[1] = remainder_stack;
                                            } else {
                                                let pos = self.position.to_centered_f64();
                                                let entity = $crate::entity::Entity::new(
                                                    world.clone(),
                                                    pos,
                                                    &puffkin_data::entity::EntityType::ITEM,
                                                );
                                                world.spawn_entity(std::sync::Arc::new(
                                                    $crate::entity::item::ItemEntity::new(
                                                        entity,
                                                        remainder_stack,
                                                    ),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if self.is_burning() && can_accept_output {
                        let mut start_cancelled = false;
                        if self.get_cooking_time_spent() == 0 {
                            if let Some(server) = world.server.upgrade() {
                                let mut start_event = $crate::plugin::api::events::inventory::furnace_start_smelt::FurnaceStartSmeltEvent::new(
                                    self.position,
                                    top_item.item.registry_key.to_string(),
                                    self.get_cooking_total_time() as u32,
                                );
                                start_event = server.plugin_manager.fire_blocking(&server, start_event);
                                if start_event.cancelled {
                                    start_cancelled = true;
                                } else {
                                    self.set_cooking_total_time(start_event.cooking_time as u16);
                                }
                            }
                        }
                        if !start_cancelled {
                            let _ = self.cooking_time_spent.try_update(
                                Ordering::Relaxed,
                                Ordering::Relaxed,
                                |spent| spent.checked_add(1),
                            );

                            if self.get_cooking_time_spent() >= self.get_cooking_total_time() {
                                self.set_cooking_time_spent(0);
                                if let Some(cooking_recipe) = furnace_recipe {
                                    self.set_cooking_total_time(self.total_cook_time(cooking_recipe));

                                    let mut smelt_cancelled = false;
                                    if let Some(server) = world.server.upgrade() {
                                        let mut smelt_event = $crate::plugin::api::events::inventory::furnace_smelt::FurnaceSmeltEvent::new(
                                            self.position,
                                            top_item.item.registry_key.to_string(),
                                            cooking_recipe.result().item.full_name().into_owned(),
                                        );
                                        smelt_event = server.plugin_manager.fire_blocking(&server, smelt_event);
                                        if smelt_event.cancelled {
                                            smelt_cancelled = true;
                                        }
                                    }
                                    if !smelt_cancelled {
                                        self.craft_recipe(Some(cooking_recipe));
                                        is_dirty = true;
                                    }
                                }
                            }
                        }
                    } else {
                        self.set_cooking_time_spent(0);
                    }
                } else if !self.is_burning() && self.get_cooking_time_spent() > 0 {
                    let _ = self.cooking_time_spent.try_update(
                        Ordering::Acquire,
                        Ordering::Acquire,
                        |v| {
                            Some(
                                v.saturating_sub(2)
                                    .min(self.cooking_total_time.load(Ordering::Acquire)),
                            )
                        },
                    );
                }

                if is_burning != self.is_burning() {
                    is_dirty = true;
                    self.show_burning(world);
                }

                if is_dirty {
                    self.mark_dirty();
                }
            }

            fn resource_location(&self) -> &'static str {
                Self::ID
            }

            fn get_position(&self) -> BlockPos {
                self.position
            }

            fn set_world(&self, world: std::sync::Weak<$crate::world::World>) {
                let _ = self.world.set(world);
            }

            fn from_nbt(nbt: &puffkin_nbt::compound::NbtCompound, position: BlockPos) -> Self
            where
                Self: Sized,
            {
                // Earlier Puffkin versions stored the timers as shorts.
                let timer = |name| AtomicU16::new(nbt.get_numeric_int(name).unwrap_or(0) as u16);
                let cooking_total_time = timer("cooking_total_time");
                let cooking_time_spent = timer("cooking_time_spent");
                let lit_total_time = timer("lit_total_time");
                let lit_time_remaining = timer("lit_time_remaining");
                let speed_multiplier_bits = AtomicU32::new(
                    nbt.get_numeric_float("speed_multiplier")
                        .unwrap_or(1.0)
                        .to_bits(),
                );
                // Load RecipesUsed from NBT (vanilla format: map of recipe ID -> craft count)
                let mut recipes_used_map = HashMap::new();
                if let Some(recipes_compound) = nbt.get_compound("RecipesUsed") {
                    for (recipe_id, tag) in &recipes_compound.child_tags {
                        if let puffkin_nbt::tag::NbtTag::Int(count) = tag {
                            recipes_used_map.insert(recipe_id.to_string(), *count as u32);
                        }
                    }
                }

                let mut furnace = Self {
                    position,
                    changes: $crate::block::entities::BlockEntityChanges::new(),
                    items: std::sync::RwLock::new(from_fn(|_| ItemStack::EMPTY.clone())),
                    cooking_total_time,
                    cooking_time_spent,
                    lit_total_time,
                    lit_time_remaining,
                    speed_multiplier_bits,
                    recipes_used: std::sync::Mutex::new(recipes_used_map),
                    set_experience_bits: AtomicU32::new(
                        nbt.get_numeric_float($crate::block::entities::furnace_like_block_entity::SET_EXPERIENCE)
                            .unwrap_or(0.0)
                            .to_bits(),
                    ),
                    world: std::sync::OnceLock::new(),
                    metadata: $crate::block::entities::ContainerMetadata::from_nbt(nbt),
                };
                puffkin_inventory::sync_read_items_from_nbt(nbt, furnace.items.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner));

                furnace
            }

            fn write_nbt(&self, nbt: &mut puffkin_nbt::compound::NbtCompound) {
                for (name, value) in self.cooking_timers() {
                    nbt.put_int(name, value);
                }
                nbt.put_float(
                    "speed_multiplier",
                    f32::from_bits(self.speed_multiplier_bits.load(Ordering::Relaxed)),
                );

                nbt.put_compound("RecipesUsed", self.recipes_used_nbt());
                let set_experience =
                    f32::from_bits(self.set_experience_bits.load(Ordering::Relaxed));
                if set_experience > 0.0 {
                    nbt.put_float(
                        $crate::block::entities::furnace_like_block_entity::SET_EXPERIENCE,
                        set_experience,
                    );
                }
                self.write_inventory_nbt(nbt, true);
                self.metadata.write_nbt(nbt);
            }

            fn apply_item_components(&self, stack: &ItemStack) {
                self.metadata.apply_item_components(stack);
                let mut items = self
                    .items
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                $crate::block::entities::apply_container_items_to_slice(stack, &mut *items);
            }

            fn collect_item_components(&self, stack: &mut ItemStack) {
                self.metadata.collect_name_only(stack);
            }

            fn collect_pick_item_components(&self, stack: &mut ItemStack) {
                self.metadata.collect_item_components(stack);
                let items = self
                    .items
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                $crate::block::entities::collect_container_items_from_slice(&*items, stack);
            }

            fn get_lock(&self) -> Option<puffkin_data::data_component_impl::LockImpl> {
                self.metadata.get_lock()
            }

            fn get_custom_name(&self) -> Option<puffkin_util::text::TextComponent> {
                self.metadata.get_custom_name()
            }

            fn get_inventory(
                self: Arc<Self>,
            ) -> Option<Arc<dyn puffkin_inventory::Inventory>> {
                Some(self)
            }

            fn changes(&self) -> Option<&$crate::block::entities::BlockEntityChanges> {
                Some(&self.changes)
            }

            fn chunk_data_nbt(&self) -> Option<puffkin_nbt::compound::NbtCompound> {
                let mut nbt = puffkin_nbt::compound::NbtCompound::new();
                for (name, value) in self.cooking_timers() {
                    nbt.put_int(name, value);
                }

                nbt.put_compound("RecipesUsed", self.recipes_used_nbt());

                if let Ok(guard) = self.items.try_read() {
                    puffkin_inventory::sync_write_items_to_nbt(&*guard, &mut nbt);
                }
                Some(nbt)
            }

            fn sends_saved_update_tag() -> bool {
                false
            }

            fn update_packet_nbt(&self) -> Option<puffkin_nbt::compound::NbtCompound> {
                None
            }

            fn bedrock_block_actor_data(&self, _state_id: puffkin_data::BlockStateId) -> Option<puffkin_nbt::compound::NbtCompound> {
                let bedrock_id = match $recipe_kind {
                    puffkin_data::recipes::CookingRecipeKind::Smelting => "Furnace",
                    puffkin_data::recipes::CookingRecipeKind::Blasting => "BlastFurnace",
                    puffkin_data::recipes::CookingRecipeKind::Smoking => "Smoker",
                    _ => "Furnace",
                };
                Some($crate::block::entities::furnace_like_block_entity::build_furnace_actor(
                    bedrock_id,
                    self.position,
                    self.get_cooking_time_spent(),
                    self.get_lit_time_remaining(),
                    self.get_lit_total_time(),
                    0,
                    None,
                ))
            }

            fn as_any(&self) -> &dyn std::any::Any {
                self
            }

            fn to_property_delegate(
                self: Arc<Self>,
            ) -> Option<Arc<dyn $crate::block::entities::PropertyDelegate>> {
                Some(self as Arc<dyn $crate::block::entities::PropertyDelegate>)
            }

            fn to_experience_container(
                self: Arc<Self>,
            ) -> Option<
                Arc<dyn $crate::block::entities::furnace_like_block_entity::ExperienceContainer>,
            > {
                Some(
                    self as Arc<
                        dyn $crate::block::entities::furnace_like_block_entity::ExperienceContainer,
                    >,
                )
            }
        }
    };
}

/// Builds the Bedrock block-actor NBT for cooking appliances (Furnace, Smoker, `BlastFurnace`).
#[must_use]
pub fn build_furnace_actor(
    id: &'static str,
    position: puffkin_util::math::position::BlockPos,
    cook_time: u16,
    lit_remaining: u16,
    lit_total: u16,
    stored_xp: i32,
    custom_name: Option<&str>,
) -> puffkin_nbt::compound::NbtCompound {
    super::bedrock::BedrockBlockActorBuilder::new(id, position)
        .custom_name(custom_name)
        .put_short("BurnTime", lit_remaining as i16)
        .put_short("BurnDuration", lit_total as i16)
        .put_short("CookTime", cook_time as i16)
        .put_short("StoredXPInt", stored_xp.clamp(0, i16::MAX as i32) as i16)
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        block::entities::{
            blasting_furnace::BlastingFurnaceBlockEntity, furnace::FurnaceBlockEntity,
        },
        world::World,
    };
    use puffkin_data::item::Item;
    use puffkin_util::math::position::BlockPos;
    use std::sync::Arc;

    fn load_raw_iron_and_coal(furnace: &impl CookingBlockEntityBase) {
        furnace.set_stack(0, ItemStack::new(2, &Item::RAW_IRON));
        furnace.set_stack(1, ItemStack::new(1, &Item::COAL));
    }

    fn ticks_to_smelt(
        furnace: &impl CookingBlockEntityBase,
        world: &Arc<World>,
        count: u8,
    ) -> Option<u32> {
        (1..=400).find(|_| {
            furnace.tick(world);
            furnace.get_output_item().item_count >= count
        })
    }

    #[tokio::test]
    async fn fuel_speed_shortens_cooking_in_fast_furnaces() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let world = crate::test_support::world(&folder);
        let pos = BlockPos::new(1, 64, 1);

        let furnace = FurnaceBlockEntity::new(pos);
        load_raw_iron_and_coal(&furnace);
        assert_eq!(ticks_to_smelt(&furnace, &world, 1), Some(200));

        let blast_furnace = BlastingFurnaceBlockEntity::new(pos);
        load_raw_iron_and_coal(&blast_furnace);
        assert_eq!(ticks_to_smelt(&blast_furnace, &world, 2), Some(200));

        // Lighting fuel rescales the progress out of 200 to one out of 100, rounded up.
        for (spent, remaining) in [(101, 49), (199, 1)] {
            let relit = BlastingFurnaceBlockEntity::new(pos);
            load_raw_iron_and_coal(&relit);
            relit.set_cooking_time_spent(spent);
            assert_eq!(ticks_to_smelt(&relit, &world, 1), Some(remaining));
        }
        Ok(())
    }

    #[test]
    fn furnace_actor_builder() {
        let pos = BlockPos::new(10, 60, 20);
        let nbt = build_furnace_actor("Smoker", pos, 150, 40, 200, 5, Some("Custom Smoker"));
        assert_eq!(nbt.get_string("id"), Some("Smoker"));
        assert_eq!(nbt.get_string("CustomName"), Some("Custom Smoker"));
        assert_eq!(nbt.get_short("CookTime"), Some(150));
        assert_eq!(nbt.get_short("BurnTime"), Some(40));
        assert_eq!(nbt.get_short("BurnDuration"), Some(200));
        assert_eq!(nbt.get_short("StoredXPInt"), Some(5));
        assert_eq!(nbt.get_bool("isMovable"), Some(true));
    }
}
