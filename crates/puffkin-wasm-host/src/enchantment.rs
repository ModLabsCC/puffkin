use super::AccessorExt;
use super::common::check_plugin_id;
use crate::puffkin::plugin::enchantments::{
    AttributeModifierSlot as WitAttributeModifierSlot, CustomEnchantment as WitCustomEnchantment,
    EnchantmentManager as WitEnchantmentManager, HostEnchantmentManager,
    HostEnchantmentManagerWithStore,
};
use crate::state::PluginHostState;
use puffkin_data::enchantment::{AttributeModifierSlot, Enchantment};
use puffkin_data::item::Item;
use puffkin_data::loaded_tags::HolderSet;
use serde_json::json;
use tracing::warn;
use wasmtime::component::{Accessor, HasSelf, Resource};

impl HostEnchantmentManager for PluginHostState {
    fn drop(&mut self, rep: Resource<WitEnchantmentManager>) -> wasmtime::Result<()> {
        self.drop(rep)
    }
}

impl HostEnchantmentManagerWithStore<PluginHostState> for HasSelf<PluginHostState> {
    async fn register_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
        enchantment: WitCustomEnchantment,
    ) -> wasmtime::Result<Result<(), String>> {
        let WitCustomEnchantment {
            id,
            description,
            max_level,
            anvil_cost,
            supported_items,
            weight,
            slots,
            mut exclusive_set,
        } = enchantment;
        let description = accessor.take_res(description)?;
        if let Err(e) = check_plugin_id("enchantment", &id) {
            return Ok(Err(e));
        }

        let supported_items = if supported_items.starts_with('#') {
            json!(supported_items)
        } else {
            json!(
                supported_items
                    .split(',')
                    .map(str::trim)
                    .collect::<Vec<_>>()
            )
        };
        let slots: Vec<_> = slots.into_iter().map(to_data_slot).collect();
        exclusive_set.retain(|other| {
            let known = Enchantment::from_name(other).is_some();
            if !known && *other != id {
                warn!(
                    "{id} excludes {other}, which is not registered. If that comes later, it has \
                     to exclude {id} instead"
                );
            }
            known
        });
        // Only enchanting tables use the costs, and what plugins register is not in their tag.
        let definition = json!({
            "description": description,
            "supported_items": supported_items,
            "weight": weight,
            "max_level": max_level,
            "min_cost": {"base": 1, "per_level_above_first": 10},
            "max_cost": {"base": 51, "per_level_above_first": 10},
            "anvil_cost": anvil_cost,
            "slots": slots,
            "exclusive_set": exclusive_set,
        });
        let server = accessor.server()?;
        Ok(server
            .datapack_manager
            .register_enchantment(&id, &definition))
    }

    async fn get_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
        id: String,
    ) -> wasmtime::Result<Option<WitCustomEnchantment>> {
        describe(accessor, &id)
    }

    async fn has_enchantment(
        _accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
        id: String,
    ) -> wasmtime::Result<bool> {
        Ok(Enchantment::from_name(&id).is_some())
    }

    async fn get_all_enchantment_ids(
        _accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
    ) -> wasmtime::Result<Vec<String>> {
        Ok(all_names())
    }
}

pub(crate) fn all_names() -> Vec<String> {
    Enchantment::all()
        .map(|enchantment| enchantment.name.to_owned())
        .collect()
}

/// What plugins get to know about the enchantment `id`.
pub(crate) fn describe(
    accessor: &Accessor<PluginHostState, HasSelf<PluginHostState>>,
    id: &str,
) -> wasmtime::Result<Option<WitCustomEnchantment>> {
    let Some(enchantment) = Enchantment::from_name(id) else {
        return Ok(None);
    };
    let exclusive_set = enchantment.exclusive_set.map(Enchantment::members);
    Ok(Some(WitCustomEnchantment {
        id: enchantment.name.to_owned(),
        description: accessor.add_res(enchantment.description.to_text())?,
        max_level: enchantment.max_level.max(1) as u32,
        anvil_cost: enchantment.anvil_cost,
        supported_items: item_names(enchantment.supported_items),
        weight: enchantment.weight.max(1) as u32,
        slots: enchantment.slots.iter().map(to_wit_slot).collect(),
        exclusive_set: exclusive_set
            .iter()
            .flatten()
            .map(|other| other.name.to_owned())
            .collect(),
    }))
}

/// `#` and the name of a tag, or the names of the items separated by commas.
fn item_names(items: HolderSet) -> String {
    match items {
        HolderSet::Tag(tag) => format!("#{}", tag.name()),
        HolderSet::AddedTag(_, name) => format!("#{name}"),
        HolderSet::Direct(ids) => {
            let names: Vec<_> = ids
                .iter()
                .filter_map(|&id| Item::from_id(id))
                .map(|item| format!("minecraft:{}", item.registry_key))
                .collect();
            names.join(",")
        }
    }
}

#[must_use]
pub const fn to_data_slot(slot: WitAttributeModifierSlot) -> AttributeModifierSlot {
    match slot {
        WitAttributeModifierSlot::Any => AttributeModifierSlot::Any,
        WitAttributeModifierSlot::MainHand => AttributeModifierSlot::MainHand,
        WitAttributeModifierSlot::OffHand => AttributeModifierSlot::OffHand,
        WitAttributeModifierSlot::Hand => AttributeModifierSlot::Hand,
        WitAttributeModifierSlot::Feet => AttributeModifierSlot::Feet,
        WitAttributeModifierSlot::Legs => AttributeModifierSlot::Legs,
        WitAttributeModifierSlot::Chest => AttributeModifierSlot::Chest,
        WitAttributeModifierSlot::Head => AttributeModifierSlot::Head,
        WitAttributeModifierSlot::Armor => AttributeModifierSlot::Armor,
        WitAttributeModifierSlot::Body => AttributeModifierSlot::Body,
        WitAttributeModifierSlot::Saddle => AttributeModifierSlot::Saddle,
    }
}

#[must_use]
pub const fn to_wit_slot(slot: &AttributeModifierSlot) -> WitAttributeModifierSlot {
    match slot {
        AttributeModifierSlot::Any => WitAttributeModifierSlot::Any,
        AttributeModifierSlot::MainHand => WitAttributeModifierSlot::MainHand,
        AttributeModifierSlot::OffHand => WitAttributeModifierSlot::OffHand,
        AttributeModifierSlot::Hand => WitAttributeModifierSlot::Hand,
        AttributeModifierSlot::Feet => WitAttributeModifierSlot::Feet,
        AttributeModifierSlot::Legs => WitAttributeModifierSlot::Legs,
        AttributeModifierSlot::Chest => WitAttributeModifierSlot::Chest,
        AttributeModifierSlot::Head => WitAttributeModifierSlot::Head,
        AttributeModifierSlot::Armor => WitAttributeModifierSlot::Armor,
        AttributeModifierSlot::Body => WitAttributeModifierSlot::Body,
        AttributeModifierSlot::Saddle => WitAttributeModifierSlot::Saddle,
    }
}
