use crate::block::entities::BlockEntityChanges;
use puffkin_inventory::Inventory;

use std::{
    array::from_fn,
    collections::HashMap,
    sync::{
        Arc, Mutex as StdMutex, RwLock,
        atomic::{AtomicU16, AtomicU32, Ordering},
    },
};

use puffkin_data::{item_stack::ItemStack, recipes::CookingRecipeKind};
use puffkin_util::math::position::BlockPos;

use crate::{
    block::entities::furnace_like_block_entity::CookingBlockEntityBase,
    impl_block_entity_for_cooking, impl_clearable_for_cooking, impl_cooking_block_entity_base,
    impl_experience_container_for_cooking, impl_inventory_for_cooking,
    impl_property_delegate_for_cooking,
};

pub struct FurnaceBlockEntity {
    pub position: BlockPos,
    pub changes: BlockEntityChanges,

    pub cooking_time_spent: AtomicU16,
    pub cooking_total_time: AtomicU16,
    pub lit_time_remaining: AtomicU16,
    pub lit_total_time: AtomicU16,
    pub speed_multiplier_bits: AtomicU32,

    pub items: RwLock<[ItemStack; Self::INVENTORY_SIZE]>,

    /// Tracks recipes used for XP calculation (vanilla `RecipesUsed` NBT format)
    /// Maps result item ID -> craft count
    pub recipes_used: StdMutex<HashMap<String, u32>>,
    /// Experience that a plugin has set, on top of the recipes
    pub set_experience_bits: AtomicU32,
    /// What a plugin made of the recipe the last time
    pub changed_result: StdMutex<Option<super::furnace_like_block_entity::ChangedResult>>,
    world: std::sync::OnceLock<std::sync::Weak<crate::world::World>>,
    pub metadata: super::ContainerMetadata,
}

impl FurnaceBlockEntity {
    pub const INVENTORY_SIZE: usize = 3;
    pub const ID: &'static str = "minecraft:furnace";

    #[must_use]
    pub fn new(position: BlockPos) -> Self {
        Self {
            position,
            changes: BlockEntityChanges::new(),
            items: RwLock::new(from_fn(|_| ItemStack::EMPTY.clone())),
            cooking_total_time: AtomicU16::new(0),
            cooking_time_spent: AtomicU16::new(0),
            lit_total_time: AtomicU16::new(0),
            lit_time_remaining: AtomicU16::new(0),
            speed_multiplier_bits: AtomicU32::new(1.0f32.to_bits()),
            recipes_used: StdMutex::new(HashMap::new()),
            set_experience_bits: AtomicU32::new(0),
            changed_result: StdMutex::new(None),
            world: std::sync::OnceLock::new(),
            metadata: super::ContainerMetadata::default(),
        }
    }
}

impl_cooking_block_entity_base!(FurnaceBlockEntity);
impl_block_entity_for_cooking!(FurnaceBlockEntity, CookingRecipeKind::Smelting);
impl_inventory_for_cooking!(FurnaceBlockEntity, CookingRecipeKind::Smelting);
impl_clearable_for_cooking!(FurnaceBlockEntity);
impl_property_delegate_for_cooking!(FurnaceBlockEntity);
impl_experience_container_for_cooking!(FurnaceBlockEntity, CookingRecipeKind::Smelting);

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_util::random::RandomSource;

    #[test]
    fn a_single_smelted_item_can_award_experience() {
        const RECIPE: &str = "minecraft:iron_ingot_from_smelting_raw_iron";
        let furnace = FurnaceBlockEntity::new(BlockPos::new(0, 0, 0));
        let random = RandomSource::from_seed(0);
        let total: i32 = (0..200)
            .map(|_| {
                furnace
                    .recipes_used
                    .lock()
                    .expect("the lock is not poisoned")
                    .insert(RECIPE.to_string(), 1);
                furnace.extract_experience_from_recipes(&random)
            })
            .sum();
        // 0.7 points per ingot
        assert!((90..=190).contains(&total), "{total}");
        assert_eq!(furnace.extract_experience_from_recipes(&random), 0);
    }
}
