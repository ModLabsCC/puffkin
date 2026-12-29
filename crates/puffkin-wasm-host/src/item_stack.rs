use super::AccessorExt;
use crate::puffkin::plugin::item_stack::HostItemStackWithStore;

use crate::puffkin::plugin::attributes::{
    Attribute as WitAttribute, AttributeModifier as WitAttributeModifier,
    ModifierOperation as WitModifierOperation,
};
use crate::puffkin::plugin::data_components::DataComponent as WitDataComponent;
use crate::puffkin::plugin::enchantments::Enchantment as WitEnchantment;
use crate::puffkin::plugin::item_stack::{
    ComponentValue as WitComponentValue, CustomEnchantmentValue as WitCustomEnchantmentValue,
    DataComponentValue as WitDataComponentValue, EnchantmentValue as WitEnchantmentValue,
    Host as ItemStackInterfaceHost, HostItemStack,
    ItemAttributeModifier as WitItemAttributeModifier, ItemProperties as WitItemProperties,
    ItemStack as ItemStackHandle,
};
use crate::puffkin::plugin::text::TextComponent as WitTextComponent;
use crate::state::PluginHostState;
use std::sync::Arc;
use tokio::sync::Mutex;
use wasmtime::component::{Accessor, HasSelf, Resource};

use super::common::{WitNbtTree, from_wit_nbt_tree, to_wit_nbt_tree};
use puffkin_data::Enchantment;
use puffkin_data::attributes::Attributes;
use puffkin_data::data_component::DataComponent;
use puffkin_data::data_component_impl::combat::{Modifier, Operation};
use puffkin_data::data_component_impl::{
    AttributeModifiersImpl, CustomNameImpl, EnchantmentsImpl, LoreImpl, MAX_ENCHANTMENT_LEVEL,
    StoredEnchantmentsImpl, TooltipDisplayImpl,
};
use puffkin_data::item::Item;
use puffkin_data::item_stack::{ItemStack, UNKNOWN_ENCHANTMENTS};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_protocol::codec::data_component::{deserialize, serialize};
use puffkin_util::{random::RandomSource, text::TextComponent};
use std::borrow::Cow;
use tracing::warn;

pub(crate) fn to_wit_data_component(id: DataComponent) -> WitDataComponent {
    // SAFETY: WIT enum is generated in the same order as the internal enum
    unsafe { std::mem::transmute(id as u8) }
}

pub(crate) fn from_wit_data_component(id: WitDataComponent) -> DataComponent {
    // SAFETY: WIT enum is generated in the same order as the internal enum
    unsafe { std::mem::transmute(id as u8) }
}

/// None for the enchantments of data packs and plugins, which the enum has no names for.
pub(crate) fn to_wit_enchantment(enchantment: &Enchantment) -> Option<WitEnchantment> {
    // SAFETY: WIT enum is generated in the same order as the built-in enchantments
    enchantment
        .is_built_in()
        .then(|| unsafe { std::mem::transmute(enchantment.id) })
}

pub(crate) fn from_wit_enchantment(id: WitEnchantment) -> &'static Enchantment {
    // Safety: WIT enum is generated in the same order as the internal enum
    Enchantment::from_id(id as u8).expect("valid enchantment ID")
}

fn levels(stack: &ItemStack) -> &[(&'static Enchantment, i32)] {
    // Vanilla `EnchantmentHelper.getComponentType`: enchanted books store their enchantments.
    if stack.item == &Item::ENCHANTED_BOOK {
        stack
            .get_data_component::<StoredEnchantmentsImpl>()
            .map_or(&[], |stored| &stored.enchantment)
    } else {
        stack
            .get_data_component::<EnchantmentsImpl>()
            .map_or(&[], |enchantments| &enchantments.enchantment)
    }
}

/// Level 0 removes the enchantment.
fn set_level(stack: &mut ItemStack, enchantment: &'static Enchantment, level: u32) {
    let mut levels = levels(stack).to_vec();
    levels.retain(|(other, _)| other.id != enchantment.id);
    if level > 0 {
        levels.push((enchantment, level.min(MAX_ENCHANTMENT_LEVEL as u32) as i32));
    }
    let enchantment = Cow::Owned(levels);
    if stack.item == &Item::ENCHANTED_BOOK {
        stack.set_data_component(StoredEnchantmentsImpl { enchantment });
    } else {
        stack.set_data_component(EnchantmentsImpl { enchantment });
    }
}

/// Like [`set_level`]. What no plugin or data pack registered only stays noted on the item.
fn set_level_by_name(stack: &mut ItemStack, name: &str, level: u32) {
    stack.remove_custom_data(UNKNOWN_ENCHANTMENTS, name);
    if let Some(enchantment) = Enchantment::from_name(name) {
        set_level(stack, enchantment, level);
    } else if level > 0 {
        stack.set_custom_data(UNKNOWN_ENCHANTMENTS, name, NbtTag::Int(level as i32));
    }
}

fn level_by_name(stack: &ItemStack, name: &str) -> Option<u32> {
    let level = levels(stack)
        .iter()
        .find(|(enchantment, _)| Enchantment::from_name(name) == Some(*enchantment))
        .map(|(_, level)| *level)
        .or_else(|| {
            stack
                .get_custom_data(UNKNOWN_ENCHANTMENTS, name)?
                .extract_int()
        })?;
    Some(level.max(1) as u32)
}

fn add_modifier(stack: &mut ItemStack, modifier: WitItemAttributeModifier) {
    let attr = super::living_entity::from_wit_attribute(modifier.attribute);
    let slot = super::enchantment::to_data_slot(modifier.slot);
    let op = from_wit_item_operation(modifier.modifier.operation);
    let mod_id = modifier.modifier.id;

    let mut current_mods = stack
        .get_data_component::<AttributeModifiersImpl>()
        .map_or_else(Vec::new, |comp| {
            comp.attribute_modifiers.clone().into_owned()
        });

    current_mods.retain(|m| !(m.r#type == attr && m.id.as_ref() == mod_id && m.slot == slot));
    current_mods.push(Modifier {
        r#type: attr,
        id: Cow::Owned(mod_id),
        amount: modifier.modifier.amount,
        operation: op,
        slot,
        display: puffkin_data::data_component_impl::ModifierDisplay::Default,
    });

    stack.set_data_component(AttributeModifiersImpl {
        attribute_modifiers: Cow::Owned(current_mods),
    });
}

fn new_stack(registry_key: &str, count: u8) -> ItemStack {
    let key = registry_key
        .strip_prefix("minecraft:")
        .unwrap_or(registry_key);
    ItemStack::new(count, Item::from_registry_key(key).unwrap_or(&Item::AIR))
}

/// Clients show the text of plugins on items in italics unless it says otherwise.
fn not_italic(mut text: TextComponent) -> TextComponent {
    text.0.style.italic.get_or_insert(false);
    text
}

#[must_use]
pub fn to_wit_attribute(attr: &Attributes) -> WitAttribute {
    // SAFETY: WIT enum is generated in the same order as the internal ID
    unsafe { std::mem::transmute(attr.id) }
}

#[must_use]
pub const fn from_wit_item_operation(op: WitModifierOperation) -> Operation {
    match op {
        WitModifierOperation::Add => Operation::AddValue,
        WitModifierOperation::MultiplyBase => Operation::AddMultipliedBase,
        WitModifierOperation::MultiplyTotal => Operation::AddMultipliedTotal,
    }
}

#[must_use]
pub const fn to_wit_item_operation(op: Operation) -> WitModifierOperation {
    match op {
        Operation::AddValue => WitModifierOperation::Add,
        Operation::AddMultipliedBase => WitModifierOperation::MultiplyBase,
        Operation::AddMultipliedTotal => WitModifierOperation::MultiplyTotal,
    }
}

impl ItemStackInterfaceHost for PluginHostState {
    fn is_item_in_tag(&mut self, item_name: String, tag: String) -> wasmtime::Result<bool> {
        use puffkin_data::tag::Taggable;
        let key = item_name.strip_prefix("minecraft:").unwrap_or(&item_name);
        let Some(item) = puffkin_data::item::Item::from_registry_key(key) else {
            return Ok(false);
        };
        Ok(item.is_tagged_with(&tag).unwrap_or(false))
    }

    fn get_items_in_tag(&mut self, tag: String) -> wasmtime::Result<Vec<String>> {
        use puffkin_data::tag::Taggable;
        Ok(puffkin_data::item::Item::get_tag_values(&tag)
            .map(|vals| vals.iter().map(str::to_string).collect())
            .unwrap_or_default())
    }

    fn get_item_tags(&mut self, item_name: String) -> wasmtime::Result<Vec<String>> {
        let key = item_name.strip_prefix("minecraft:").unwrap_or(&item_name);
        let Some(item) = puffkin_data::item::Item::from_registry_key(key) else {
            return Ok(Vec::new());
        };
        let item_id = item.id;
        Ok(puffkin_data::loaded_tags::snapshot()
            .all(puffkin_data::tag::RegistryKey::Item)
            .into_iter()
            .filter(|(_, ids)| ids.contains(&item_id))
            .map(|(name, _)| name.to_string())
            .collect())
    }
}

impl HostItemStack for PluginHostState {
    fn new(
        &mut self,
        registry_key: String,
        count: u8,
    ) -> wasmtime::Result<Resource<ItemStackHandle>> {
        self.add(Arc::new(Mutex::new(new_stack(&registry_key, count))))
    }

    fn create(
        &mut self,
        registry_key: String,
        count: u8,
        properties: WitItemProperties,
    ) -> wasmtime::Result<Resource<ItemStackHandle>> {
        let mut stack = new_stack(&registry_key, count);
        let mut components = NbtCompound::new();
        for component in &properties.components {
            let value = from_wit_nbt_tree(&component.value).map_err(wasmtime::Error::msg)?;
            components.put(&component.name, value);
        }
        stack.read_components(&components);
        for WitComponentValue { name, .. } in &properties.components {
            let id = DataComponent::try_from_name(name.trim_start_matches('!'));
            if !stack.patch.iter().any(|(read, _)| Some(*read) == id) {
                let plugin = self.name.as_deref().unwrap_or("unknown");
                warn!("Plugin {plugin} made {registry_key} without {name}, which it cannot have");
            }
        }

        if let Some(name) = properties.name {
            let name = not_italic(self.take(name)?);
            stack.set_data_component(CustomNameImpl { name });
        }
        if !properties.lore.is_empty() {
            let lines = properties.lore.into_iter();
            let lines = lines.map(|line| self.take(line).map(not_italic));
            stack.set_lore(lines.collect::<Result<_, _>>()?);
        }
        for value in properties.enchantments {
            set_level(
                &mut stack,
                from_wit_enchantment(value.enchantment),
                value.level,
            );
        }
        for value in properties.custom_enchantments {
            set_level_by_name(&mut stack, &value.enchantment_id, value.level);
        }
        for modifier in properties.attribute_modifiers {
            add_modifier(&mut stack, modifier);
        }
        for data in properties.custom_data {
            let value = from_wit_nbt_tree(&data.value).map_err(wasmtime::Error::msg)?;
            stack.set_custom_data(&data.namespace, &data.key, value);
        }
        if !properties.hidden.is_empty() {
            let hidden = properties.hidden.into_iter().map(from_wit_data_component);
            let mut display = stack
                .get_data_component::<TooltipDisplayImpl>()
                .cloned()
                .unwrap_or_default();
            display.hidden_components.to_mut().extend(hidden);
            stack.set_data_component(display);
        }
        self.add(Arc::new(Mutex::new(stack)))
    }

    fn from_nbt(
        &mut self,
        nbt_data: WitNbtTree,
    ) -> wasmtime::Result<Option<Resource<ItemStackHandle>>> {
        let Ok(NbtTag::Compound(compound)) = from_wit_nbt_tree(&nbt_data) else {
            return Ok(None);
        };
        let Some(stack) = puffkin_data::item_stack::ItemStack::read_item_stack(&compound) else {
            return Ok(None);
        };
        Ok(Some(self.add(Arc::new(Mutex::new(stack)))?))
    }

    fn drop(&mut self, rep: Resource<ItemStackHandle>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl HostItemStackWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn get_registry_key(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<String> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.item.registry_key.to_string())
    }

    async fn get_count(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<u8> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.item_count)
    }

    async fn set_count(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        count: u8,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        stack.item_count = count;
        Ok(())
    }

    async fn get_max_count(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<u8> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.get_max_stack_size())
    }

    async fn clone(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Resource<ItemStackHandle>> {
        let cloned = accessor.get_res(&res)?.lock().await.clone();
        accessor.add_res(Arc::new(Mutex::new(cloned)))
    }

    async fn with_count(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        count: u8,
    ) -> wasmtime::Result<Resource<ItemStackHandle>> {
        let cloned = accessor.get_res(&res)?.lock().await.copy_with_count(count);
        accessor.add_res(Arc::new(Mutex::new(cloned)))
    }

    async fn is_similar(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        other: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<bool> {
        let other_stack = accessor.take_res(other)?.lock().await.clone();
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.are_items_and_components_equal(&other_stack))
    }

    async fn get_damage(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<i32> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.get_damage())
    }

    async fn set_damage(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        damage: i32,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        stack.set_damage(damage);
        Ok(())
    }

    async fn damage_item(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        amount: i32,
    ) -> wasmtime::Result<bool> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        let result = stack.damage_item(amount, &RandomSource::default());
        Ok(result == puffkin_data::item_stack::DamageResult::Broken)
    }

    async fn get_max_damage(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<i32> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.get_max_damage().unwrap_or(0))
    }

    async fn is_damageable(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<bool> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.is_damageable())
    }

    async fn is_unbreakable(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<bool> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.is_unbreakable())
    }

    async fn set_unbreakable(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        unbreakable: bool,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        if unbreakable {
            stack.set_data_component(puffkin_data::data_component_impl::UnbreakableImpl);
        } else {
            stack.remove_data_component(puffkin_data::data_component::DataComponent::Unbreakable);
        }
        Ok(())
    }

    async fn has_tag(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        tag: String,
    ) -> wasmtime::Result<bool> {
        use puffkin_data::tag::Taggable;
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.item.is_tagged_with(&tag).unwrap_or(false))
    }

    async fn get_tags(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Vec<String>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        let item_id = stack.item.id;
        Ok(puffkin_data::loaded_tags::snapshot()
            .all(puffkin_data::tag::RegistryKey::Item)
            .into_iter()
            .filter(|(_, ids)| ids.contains(&item_id))
            .map(|(name, _)| name.to_string())
            .collect())
    }

    async fn is_correct_for_drops(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        block_name: String,
    ) -> wasmtime::Result<bool> {
        let Some(block) = puffkin_data::Block::from_name(&block_name) else {
            return Ok(false);
        };
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.is_correct_for_drops(block))
    }

    async fn get_mining_speed(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        block_name: String,
    ) -> wasmtime::Result<f32> {
        let Some(block) = puffkin_data::Block::from_name(&block_name) else {
            return Ok(1.0);
        };
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.get_speed(block))
    }

    async fn get_repair_cost(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<i32> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.get_repair_cost())
    }

    async fn set_repair_cost(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        cost: i32,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        stack.set_repair_cost(cost);
        Ok(())
    }

    async fn get_item_model(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Option<String>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack
            .get_data_component::<puffkin_data::data_component_impl::ItemModelImpl>()
            .map(|m| m.id.to_string()))
    }

    async fn set_item_model(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        model: Option<String>,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        if let Some(model) = model {
            stack.set_data_component(puffkin_data::data_component_impl::ItemModelImpl {
                id: model.into(),
            });
        } else {
            stack.remove_data_component(puffkin_data::data_component::DataComponent::ItemModel);
        }
        Ok(())
    }

    async fn get_enchantment_glint_override(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Option<bool>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack
            .get_data_component::<puffkin_data::data_component_impl::EnchantmentGlintOverrideImpl>()
            .map(|g| g.glint))
    }

    async fn set_enchantment_glint_override(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        glint: Option<bool>,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        if let Some(glint) = glint {
            stack.set_data_component(
                puffkin_data::data_component_impl::EnchantmentGlintOverrideImpl { glint },
            );
        } else {
            stack.remove_data_component(
                puffkin_data::data_component::DataComponent::EnchantmentGlintOverride,
            );
        }
        Ok(())
    }

    async fn get_enchantments(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Vec<WitEnchantmentValue>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(levels(&stack)
            .iter()
            .filter_map(|(enchantment, level)| {
                Some(WitEnchantmentValue {
                    enchantment: to_wit_enchantment(enchantment)?,
                    level: *level as u32,
                })
            })
            .collect())
    }

    async fn add_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        enchantment: WitEnchantment,
        level: u32,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        set_level(&mut stack, from_wit_enchantment(enchantment), level);
        Ok(())
    }

    async fn remove_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        enchantment: WitEnchantment,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        set_level(&mut stack, from_wit_enchantment(enchantment), 0);
        Ok(())
    }

    async fn get_custom_enchantments(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Vec<WitCustomEnchantmentValue>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        let mut result = Vec::new();

        if let Some(kept) = stack
            .custom_data_compound()
            .and_then(|data| data.get_compound(UNKNOWN_ENCHANTMENTS))
        {
            for (k, v) in &kept.child_tags {
                if let Some(lvl) = v.extract_int() {
                    result.push(WitCustomEnchantmentValue {
                        enchantment_id: k.to_string(),
                        level: (lvl.max(1)) as u32,
                    });
                }
            }
        }

        for (enchantment, level) in levels(&stack) {
            if !result.iter().any(|e| e.enchantment_id == enchantment.name) {
                result.push(WitCustomEnchantmentValue {
                    enchantment_id: enchantment.name.to_string(),
                    level: (*level).max(1) as u32,
                });
            }
        }

        Ok(result)
    }

    async fn add_custom_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        enchantment_id: String,
        level: u32,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;

        set_level_by_name(&mut stack, &enchantment_id, level);
        Ok(())
    }

    async fn remove_custom_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        enchantment_id: String,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;

        set_level_by_name(&mut stack, &enchantment_id, 0);
        Ok(())
    }

    async fn get_custom_enchantment_level(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        enchantment_id: String,
    ) -> wasmtime::Result<Option<u32>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;

        Ok(level_by_name(&stack, &enchantment_id))
    }

    async fn has_custom_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        enchantment_id: String,
    ) -> wasmtime::Result<bool> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;

        Ok(level_by_name(&stack, &enchantment_id).is_some())
    }

    async fn get_attribute_modifiers(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Vec<WitItemAttributeModifier>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        let mut modifiers = Vec::new();
        if let Some(comp) = stack.get_data_component::<AttributeModifiersImpl>() {
            for m in comp.attribute_modifiers.iter() {
                modifiers.push(WitItemAttributeModifier {
                    attribute: to_wit_attribute(m.r#type),
                    modifier: WitAttributeModifier {
                        id: m.id.to_string(),
                        amount: m.amount,
                        operation: to_wit_item_operation(m.operation),
                    },
                    slot: super::enchantment::to_wit_slot(&m.slot),
                });
            }
        }
        Ok(modifiers)
    }

    async fn add_attribute_modifier(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        modifier: WitItemAttributeModifier,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        add_modifier(&mut *stack.lock().await, modifier);
        Ok(())
    }

    async fn remove_attribute_modifiers(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        attribute: WitAttribute,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        let attr = super::living_entity::from_wit_attribute(attribute);

        if let Some(comp) = stack.get_data_component::<AttributeModifiersImpl>() {
            let mut current_mods = comp.attribute_modifiers.clone().into_owned();
            current_mods.retain(|m| m.r#type != attr);
            if current_mods.is_empty() {
                stack
                    .patch
                    .retain(|(id, _)| *id != DataComponent::AttributeModifiers);
            } else {
                stack.set_data_component(AttributeModifiersImpl {
                    attribute_modifiers: Cow::Owned(current_mods),
                });
            }
        }

        Ok(())
    }

    async fn clear_attribute_modifiers(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        stack
            .patch
            .retain(|(id, _)| *id != DataComponent::AttributeModifiers);
        Ok(())
    }

    async fn get_lore(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Vec<Resource<WitTextComponent>>> {
        let stack = accessor.get_res(&res)?;
        let lines = {
            let stack = stack.lock().await;
            stack
                .get_data_component::<LoreImpl>()
                .map_or_else(Vec::new, |lore| lore.lines.clone())
        };

        lines
            .into_iter()
            .map(|line| accessor.add_res(line))
            .collect()
    }

    async fn set_lore(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        lore: Vec<Resource<WitTextComponent>>,
    ) -> wasmtime::Result<()> {
        let lore = lore
            .into_iter()
            .map(|line| accessor.take_res(line))
            .collect::<Result<_, _>>()?;
        let stack = accessor.get_res(&res)?;
        stack.lock().await.set_lore(lore);
        Ok(())
    }

    async fn add_lore(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        line: Resource<WitTextComponent>,
    ) -> wasmtime::Result<()> {
        let line = accessor.take_res(line)?;
        let stack = accessor.get_res(&res)?;
        stack.lock().await.add_lore(line);
        Ok(())
    }

    async fn get_name(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Resource<WitTextComponent>> {
        let name = accessor.get_res(&res)?.lock().await.translated_name();
        accessor.add_res(name)
    }

    async fn get_custom_name(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Option<Resource<WitTextComponent>>> {
        let stack = accessor.get_res(&res)?.clone();
        let stack = stack.lock().await;
        if let Some((_, Some(data))) = stack
            .patch
            .iter()
            .find(|(id, _)| *id == DataComponent::CustomName)
            && let Some(name_impl) = data.as_any().downcast_ref::<CustomNameImpl>()
        {
            return Ok(Some(accessor.add_res(name_impl.name.clone())?));
        }
        Ok(None)
    }

    async fn set_custom_name(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        name: Option<Resource<WitTextComponent>>,
    ) -> wasmtime::Result<()> {
        let name = name.map(|r| accessor.take_res(r)).transpose()?;
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        if let Some(name) = name {
            if let Some((_, data)) = stack
                .patch
                .iter_mut()
                .find(|(id, _)| *id == DataComponent::CustomName)
            {
                *data = Some(Box::new(CustomNameImpl { name }));
            } else {
                stack.patch.push((
                    DataComponent::CustomName,
                    Some(Box::new(CustomNameImpl { name })),
                ));
            }
        } else {
            stack
                .patch
                .retain(|(id, _)| *id != DataComponent::CustomName);
        }
        Ok(())
    }

    async fn set_custom_data(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        namespace: String,
        key: String,
        value: WitNbtTree,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        let value = from_wit_nbt_tree(&value).map_err(wasmtime::Error::msg)?;
        stack.set_custom_data(&namespace, &key, value);
        Ok(())
    }

    async fn get_custom_data(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<Option<WitNbtTree>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.get_custom_data(&namespace, &key).map(to_wit_nbt_tree))
    }

    async fn remove_custom_data(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        stack.remove_custom_data(&namespace, &key);
        Ok(())
    }

    async fn has_custom_data(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        namespace: String,
        key: String,
    ) -> wasmtime::Result<bool> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack.has_custom_data(&namespace, &key))
    }

    async fn get_components(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Vec<WitDataComponentValue>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        let mut components = Vec::new();
        for (id, data) in &stack.patch {
            if let Some(data) = data {
                let mut buf = Vec::new();
                if serialize(*id, data.as_ref(), &mut buf).is_ok() {
                    components.push(WitDataComponentValue {
                        component: to_wit_data_component(*id),
                        value: buf,
                    });
                }
            }
        }
        Ok(components)
    }

    async fn set_component(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        component: WitDataComponent,
        value: Vec<u8>,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        let id = from_wit_data_component(component);
        let mut cursor = std::io::Cursor::new(value);

        if let Ok(component_impl) = deserialize(id, &mut cursor) {
            if let Some((_, data)) = stack.patch.iter_mut().find(|(pid, _)| *pid == id) {
                *data = Some(component_impl);
            } else {
                stack.patch.push((id, Some(component_impl)));
            }
        }
        Ok(())
    }

    async fn remove_component(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        component: WitDataComponent,
    ) -> wasmtime::Result<()> {
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        let id = from_wit_data_component(component);
        stack.patch.retain(|(pid, _)| *pid != id);
        Ok(())
    }

    async fn to_nbt(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Result<Option<WitNbtTree>, String>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        if stack.is_empty() {
            return Ok(Ok(None));
        }
        let Some(compound) = stack.to_nbt() else {
            return Ok(Err(
                "Failed to serialize non-empty item stack to NBT".to_string()
            ));
        };
        Ok(Ok(Some(to_wit_nbt_tree(NbtTag::Compound(compound)))))
    }

    async fn get_raw_custom_data(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
    ) -> wasmtime::Result<Option<WitNbtTree>> {
        let stack = accessor.get_res(&res)?;
        let stack = stack.lock().await;
        Ok(stack
            .get_data_component::<puffkin_data::data_component_impl::CustomDataImpl>()
            .map(|c| to_wit_nbt_tree(NbtTag::Compound(c.data.clone()))))
    }

    async fn set_raw_custom_data(
        accessor: &Accessor<PluginHostState, Self>,
        res: Resource<ItemStackHandle>,
        nbt_data: WitNbtTree,
    ) -> wasmtime::Result<Result<(), String>> {
        let tag = match from_wit_nbt_tree(&nbt_data) {
            Ok(tag) => tag,
            Err(e) => return Ok(Err(format!("Invalid NBT tree: {e}"))),
        };
        let NbtTag::Compound(compound) = tag else {
            return Ok(Err(
                "Expected a root NBT compound tag for custom data".to_string()
            ));
        };
        let stack = accessor.get_res(&res)?;
        let mut stack = stack.lock().await;
        stack.set_data_component(puffkin_data::data_component_impl::CustomDataImpl::new(
            compound,
        ));
        Ok(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::puffkin::plugin::item_stack::CustomDataValue as WitCustomDataValue;
    use puffkin_core::command::{snbt::SnbtParser, string_reader::StringReader};
    use puffkin_util::text::color::NamedColor;

    #[test]
    fn enchantments_go_where_vanilla_has_them() {
        for item in [&Item::DIAMOND_SWORD, &Item::ENCHANTED_BOOK] {
            let plain = ItemStack::new(1, item);
            let mut stack = plain.clone();
            // What an older version noted instead.
            stack.set_custom_data(UNKNOWN_ENCHANTMENTS, "minecraft:mending", NbtTag::Int(1));

            set_level_by_name(&mut stack, "minecraft:mending", 1);
            set_level_by_name(&mut stack, "test:lifesteal", 300);
            assert_eq!(levels(&stack), [(&Enchantment::MENDING, 1)]);
            assert_eq!(
                stack
                    .get_data_component::<StoredEnchantmentsImpl>()
                    .is_some(),
                item == &Item::ENCHANTED_BOOK
            );
            assert_eq!(level_by_name(&stack, "mending"), Some(1));
            assert_eq!(level_by_name(&stack, "test:lifesteal"), Some(300));
            assert_eq!(level_by_name(&stack, "minecraft:sharpness"), None);

            set_level_by_name(&mut stack, "minecraft:mending", 0);
            set_level_by_name(&mut stack, "test:lifesteal", 0);
            assert!(stack.are_items_and_components_equal(&plain));
        }
    }

    #[test]
    fn an_item_gets_everything_in_one_call() {
        let mut state = PluginHostState::new();
        let mut text = |text: TextComponent| state.add(text).expect("insert text");
        let component = |name: &str, value: NbtTag| WitComponentValue {
            name: name.into(),
            value: to_wit_nbt_tree(value),
        };
        let properties = WitItemProperties {
            name: Some(text(
                TextComponent::text("Fire sword").color_named(NamedColor::Red),
            )),
            lore: vec![
                text(TextComponent::text("Burns")),
                text(TextComponent::text("Hot").italic()),
            ],
            enchantments: vec![WitEnchantmentValue {
                enchantment: WitEnchantment::Sharpness,
                level: 3,
            }],
            custom_enchantments: vec![WitCustomEnchantmentValue {
                enchantment_id: "minecraft:unbreaking".into(),
                level: 2,
            }],
            attribute_modifiers: vec![WitItemAttributeModifier {
                attribute: WitAttribute::MaxHealth,
                modifier: WitAttributeModifier {
                    id: "test:health".into(),
                    amount: 4.0,
                    operation: WitModifierOperation::Add,
                },
                slot: crate::puffkin::plugin::enchantments::AttributeModifierSlot::OffHand,
            }],
            custom_data: vec![WitCustomDataValue {
                namespace: "test".into(),
                key: "action".into(),
                value: to_wit_nbt_tree(NbtTag::String("burn".into())),
            }],
            hidden: vec![WitDataComponent::Enchantments],
            components: vec![
                component("unbreakable", NbtTag::Compound(NbtCompound::new())),
                component("minecraft:item_model", NbtTag::String("test:fire".into())),
                component("!minecraft:rarity", NbtTag::Compound(NbtCompound::new())),
                component("minecraft:no_such_component", NbtTag::Int(1)),
            ],
        };
        let item = HostItemStack::create(&mut state, "diamond_sword".into(), 1, properties)
            .expect("create item");
        let stack = state.get(&item).expect("get item").blocking_lock().clone();
        let components = stack.to_nbt().expect("an item");
        let components = components.get_compound("components").expect("components");

        let snbt = |text: &str| SnbtParser::parse_for_commands(&mut StringReader::new(text));
        // The format of vanilla's `/give`
        for (name, expected) in [
            (
                "custom_name",
                r#"{text: "Fire sword", color: "red", italic: 0b}"#,
            ),
            (
                "lore",
                r#"[{text: "Burns", italic: 0b}, {text: "Hot", italic: 1b}]"#,
            ),
            (
                "enchantments",
                r#"{"minecraft:sharpness": 3, "minecraft:unbreaking": 2}"#,
            ),
            ("custom_data", r#"{test: {action: "burn"}}"#),
            ("unbreakable", "{}"),
            ("item_model", r#""test:fire""#),
        ] {
            let component = components.get(&format!("minecraft:{name}"));
            let expected = snbt(expected).expect("valid SNBT");
            assert_eq!(component, Some(&expected), "{name}");
        }
        assert!(components.has("!minecraft:rarity"));
        let display = components
            .get("minecraft:tooltip_display")
            .expect("display");
        assert!(
            display
                .to_string()
                .contains(r#"hidden_components: ["minecraft:enchantments"]"#)
        );
        // The sword keeps its own damage and speed
        let modifiers = stack.get_data_component::<AttributeModifiersImpl>();
        let modifiers = &modifiers.expect("modifiers").attribute_modifiers;
        let ids: Vec<_> = modifiers.iter().map(|modifier| &*modifier.id).collect();
        assert_eq!(
            ids,
            [
                "minecraft:base_attack_damage",
                "minecraft:base_attack_speed",
                "test:health"
            ]
        );
    }
}
