use super::AccessorExt;
use crate::puffkin::plugin::enchantments::{
    AttributeModifierSlot as WitAttributeModifierSlot, CustomEnchantment as WitCustomEnchantment,
    EnchantmentManager as WitEnchantmentManager, HostEnchantmentManager,
    HostEnchantmentManagerWithStore,
};
use crate::state::PluginHostState;
use puffkin_core::server::enchantment::CustomEnchantmentEntry;
use puffkin_data::enchantment::{AttributeModifierSlot, Enchantment};
use puffkin_data::item::Item;
use puffkin_data::loaded_tags::HolderSet;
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
        let description = accessor.take_res(enchantment.description)?;
        let entry = CustomEnchantmentEntry {
            id: enchantment.id,
            description,
            max_level: enchantment.max_level,
            anvil_cost: enchantment.anvil_cost,
            supported_items: enchantment.supported_items,
            weight: enchantment.weight,
            slots: enchantment.slots.into_iter().map(to_data_slot).collect(),
            exclusive_set: enchantment.exclusive_set,
        };

        let server = accessor.server()?;
        Ok(server.enchantment_manager.register(entry).await)
    }

    async fn get_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
        id: String,
    ) -> wasmtime::Result<Option<WitCustomEnchantment>> {
        let server = accessor.server()?;

        if let Some(entry) = server.enchantment_manager.get(&id).await {
            let description = accessor.add_res(entry.description)?;
            return Ok(Some(WitCustomEnchantment {
                id: entry.id,
                description,
                max_level: entry.max_level,
                anvil_cost: entry.anvil_cost,
                supported_items: entry.supported_items,
                weight: entry.weight,
                slots: entry.slots.iter().map(to_wit_slot).collect(),
                exclusive_set: entry.exclusive_set,
            }));
        }

        describe(accessor, &id)
    }

    async fn has_enchantment(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
        id: String,
    ) -> wasmtime::Result<bool> {
        let server = accessor.server()?;
        if server.enchantment_manager.has(&id).await {
            return Ok(true);
        }
        Ok(Enchantment::from_name(&id).is_some())
    }

    async fn get_all_enchantment_ids(
        accessor: &Accessor<PluginHostState, Self>,
        _res: Resource<WitEnchantmentManager>,
    ) -> wasmtime::Result<Vec<String>> {
        let server = accessor.server()?;
        let mut ids = server.enchantment_manager.get_all_ids().await;
        ids.extend(Enchantment::all().map(|enchantment| enchantment.name.to_owned()));
        Ok(ids)
    }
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
