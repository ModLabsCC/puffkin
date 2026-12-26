//! Inventory items: container content and slots, cursor, player inventory, equipment, and the
//! creative slots and clicks sent back.

use crate::legacy::{LegacyReadExt, LegacyWriteExt, ids::clientbound::play};
use puffkin_data::{
    data_component::DataComponent, entity::EntityType, item_stack::ItemStack,
    packet::CURRENT_MC_VERSION,
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_protocol::{
    VarInt,
    codec::item_stack_seralizer::ItemStackSerializer,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::slot_to_version;
use crate::remap::{
    data_component_type_id_remap::remap_data_component_type_id_from_version,
    item_id_remap::remap_item_id_from_version,
};
use crate::translate::{
    item::{
        ItemFormat, NestedItemFormat,
        component::{self, Tooltip, hide_tooltip_ids},
        damaged_item_id_to_current,
        name::substituted_item,
        nbt::patch_to_current as nbt_to_current,
        write_item_for_version,
    },
    known_entities::KnownEntities,
    nbt::read_item_nbt,
};

eras! {
    pub enum ContainerFormat {
        /// i16 slot count, no state id or carried item.
        V1_7 = V_1_7_2,
        /// State id, var int slot count and carried item.
        V1_17_1 = V_1_17_1,
    }
}

eras! {
    pub enum EquipmentFormat {
        /// i32 entity, one i16 slot with the old slot order.
        V1_7 = V_1_7_2,
        /// Var int entity.
        V1_8 = V_1_8,
        /// Var int slot.
        V1_9 = V_1_9,
        /// Every slot, the high bit marking more to follow.
        V1_16 = V_1_16,
    }
}

eras! {
    pub enum ClientItemFormat {
        /// Items in the client's `ItemStack` layout, see [`ItemFormat`].
        Legacy = V_1_7_2,
        /// Length-prefixed components in creative slots, hashed stacks in clicks; same as 26.4.
        V1_21_5 = V_1_21_5,
    }
}

eras! {
    pub enum ClickFormat {
        /// Action number, byte click type, the clicked item instead of changed slots.
        V1_7 = V_1_7_2,
        /// Var int click type.
        V1_9 = V_1_9,
        /// Changed slots and carried item, no action number.
        V1_17 = V_1_17,
        /// State id.
        V1_17_1 = V_1_17_1,
    }
}

/// A stack from a client below 1.21.5, with the 26.4 item id.
enum ClientItem {
    Empty,
    Stack {
        id: u16,
        count: i32,
        /// As in an untrusted stack.
        patch: Vec<u8>,
    },
}

/// A stack from a client before 1.20.5.
struct NbtItem {
    id: u16,
    count: i32,
    /// `0` since 1.13.
    damage: i16,
    nbt: Option<NbtCompound>,
}

/// `None` when unreadable: components before 1.21.5 carry no length.
// TODO: the components since 1.20.5, which only clicks bring here
fn read_legacy_item(read: &mut &[u8], version: JavaMinecraftVersion) -> Option<ClientItem> {
    /// Nothing added or removed.
    const NO_COMPONENTS: [u8; 2] = [0, 0];

    if ItemFormat::of(version) == ItemFormat::V1_20_5 {
        let count = read.get_var_int().ok()?.0;
        if count <= 0 {
            return Some(ClientItem::Empty);
        }
        let id = u16::try_from(read.get_var_int().ok()?.0).ok()?;
        let mut id = remap_item_id_from_version(id, version);
        patch_to_current(read, version, false, 0, &mut id, &mut Vec::new())?;
        let patch = NO_COMPONENTS.to_vec();
        return Some(ClientItem::Stack { id, count, patch });
    }
    let Some(item) = read_nbt_item(read, version)?.filter(|item| item.count > 0) else {
        return Some(ClientItem::Empty);
    };
    let mut id = item.id;
    let patch = nbt_to_current(&mut id, item.damage, item.nbt.as_ref(), version);
    Some(ClientItem::Stack {
        id,
        count: item.count,
        patch: patch.unwrap_or_else(|| NO_COMPONENTS.to_vec()),
    })
}

/// A stack before 1.20.5; the inner `None` is an empty one.
fn read_nbt_item(read: &mut &[u8], version: JavaMinecraftVersion) -> Option<Option<NbtItem>> {
    let format = ItemFormat::of(version);
    let id = if format >= ItemFormat::V1_13_2 {
        if !read.get_bool().ok()? {
            return Some(None);
        }
        u16::try_from(read.get_var_int().ok()?.0).ok()?
    } else {
        let Ok(id) = u16::try_from(read.get_i16_be().ok()?) else {
            return Some(None);
        };
        id
    };
    let count = i32::from(read.get_i8().ok()?);
    let damaged = format == ItemFormat::V1_7;
    let damage = if damaged { read.get_i16_be().ok()? } else { 0 };
    let nbt = read_item_nbt(read, version)?;
    let id = if damaged {
        damaged_item_id_to_current(id, damage, nbt.as_ref(), version)
    } else {
        remap_item_id_from_version(id, version)
    };
    Some(Some(NbtItem {
        id,
        count,
        damage,
        nbt,
    }))
}

/// The NBT of the book in a message of a client before 1.17.1.
pub fn read_book(read: &mut &[u8], version: JavaMinecraftVersion) -> Option<NbtCompound> {
    Some(read_nbt_item(read, version)??.nbt.unwrap_or_default())
}

/// A legacy stack as 26.4's untrusted stack.
fn write_untrusted(item: &ClientItem, out: &mut Vec<u8>) -> Option<()> {
    match item {
        ClientItem::Empty => out.write_var_int(&VarInt(0)).ok(),
        ClientItem::Stack { id, count, patch } => {
            out.write_var_int(&VarInt(*count)).ok()?;
            out.write_var_int(&VarInt(i32::from(*id))).ok()?;
            out.extend_from_slice(patch);
            Some(())
        }
    }
}

/// A legacy stack as 26.4's hashed stack, without components.
fn write_hashed(item: &ClientItem, out: &mut Vec<u8>) -> Option<()> {
    match *item {
        ClientItem::Empty => out.write_bool(false).ok(),
        ClientItem::Stack { id, count, .. } => {
            out.write_bool(true).ok()?;
            out.write_var_int(&VarInt(i32::from(id))).ok()?;
            out.write_var_int(&VarInt(count)).ok()?;
            out.write_var_int(&VarInt(0)).ok()?;
            out.write_var_int(&VarInt(0)).ok()
        }
    }
}

fn read_item(read: &mut &[u8]) -> Option<ItemStack> {
    Some(ItemStackSerializer::read(read).ok()?.to_stack())
}

fn write_item(read: &mut &[u8], version: JavaMinecraftVersion, out: &mut Vec<u8>) -> Option<()> {
    write_item_for_version(&read_item(read)?, version, out).ok()
}

/// A stack as [`write_item_for_version`] writes it. `None` when unreadable.
pub fn read_item_for_version(read: &mut &[u8], version: JavaMinecraftVersion) -> Option<ItemStack> {
    let mut out = Vec::new();
    if ItemFormat::of(version) < ItemFormat::V1_20_5 {
        write_untrusted(&read_legacy_item(read, version)?, &mut out)?;
        let item = ItemStackSerializer::read_length_prefixed_optional(&mut out.as_slice());
        return Some(item.ok()?.to_stack());
    }
    let count = read.get_var_int().ok()?;
    if count.0 <= 0 {
        return Some(ItemStack::EMPTY.clone());
    }
    let mut id = item_id_to_current(read, version)?;
    let mut patch = Vec::new();
    patch_to_current(read, version, false, 0, &mut id, &mut patch)?;
    out.write_var_int(&count).ok()?;
    out.write_var_int(&VarInt(i32::from(id))).ok()?;
    out.extend_from_slice(&patch);
    read_item(&mut out.as_slice())
}

/// `CONTAINER_SET_CONTENT`.
pub fn container_set_content_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let format = ContainerFormat::of(version);
    let container_id = payload
        .get_container_id(&puffkin_data::packet::CURRENT_MC_VERSION)
        .ok()?;
    let state_id = payload.get_var_int().ok()?;
    let count = payload.get_var_int().ok()?;

    // Player inventory (window 0) had 45 slots before 1.9 (no offhand slot 45).
    let drop_offhand =
        version < JavaMinecraftVersion::V_1_9 && container_id.0 == 0 && count.0 == 46;
    let written_count = if drop_offhand { 45 } else { count.0 };

    let mut out = Vec::with_capacity(payload.len());
    out.write_container_id_legacy(&container_id, &version)
        .ok()?;
    if format >= ContainerFormat::V1_17_1 {
        out.write_var_int(&state_id).ok()?;
        out.write_var_int(&VarInt(written_count)).ok()?;
    } else {
        out.write_i16_be(i16::try_from(written_count).ok()?).ok()?;
    }
    for _ in 0..written_count {
        write_item(&mut payload, version, &mut out)?;
    }
    if drop_offhand {
        read_item(&mut payload)?;
    }
    if format >= ContainerFormat::V1_17_1 {
        write_item(&mut payload, version, &mut out)?;
    }
    Some(out)
}

/// The cursor item in `CONTAINER_SET_CONTENT`, which clients before 1.17.1 get in a packet of its
/// own.
pub fn cursor_item_from_content(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    payload
        .get_container_id(&puffkin_data::packet::CURRENT_MC_VERSION)
        .ok()?;
    payload.get_var_int().ok()?; // State id
    for _ in 0..payload.get_var_int().ok()?.0 {
        read_item(&mut payload)?;
    }
    set_cursor_item_packet_from_current(payload, version)
}

/// `CONTAINER_SET_SLOT`.
pub fn container_set_slot_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let container_id = payload
        .get_container_id(&puffkin_data::packet::CURRENT_MC_VERSION)
        .ok()?;
    let state_id = payload.get_var_int().ok()?;
    let slot = payload.get_i16_be().ok()?;
    if version < JavaMinecraftVersion::V_1_9 && container_id.0 == 0 && slot == 45 {
        return None;
    }

    let mut out = Vec::new();
    out.write_container_id_legacy(&container_id, &version)
        .ok()?;
    if ContainerFormat::of(version) >= ContainerFormat::V1_17_1 {
        out.write_var_int(&state_id).ok()?;
    }
    out.write_i16_be(slot).ok()?;
    write_item(&mut payload, version, &mut out)?;
    Some(out)
}

/// `SET_CURSOR_ITEM` (`CONTAINER_SET_SLOT` window -1, slot -1 before 1.21.2).
pub fn set_cursor_item_packet_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    if version >= JavaMinecraftVersion::V_1_21_2 {
        let id = play::SET_CURSOR_ITEM.to_id(version);
        let mut out = Vec::new();
        write_item(&mut payload, version, &mut out)?;
        return (id != -1).then_some((id, out));
    }
    let id = play::CONTAINER_SET_SLOT.to_id(version);
    if id == -1 {
        return None;
    }
    let mut out = Vec::new();
    out.write_u8(0xFF).ok()?; // window -1
    if ContainerFormat::of(version) >= ContainerFormat::V1_17_1 {
        out.write_var_int(&VarInt(0)).ok()?;
    }
    out.write_i16_be(-1).ok()?;
    write_item(&mut payload, version, &mut out)?;
    Some((id, out))
}

/// `SET_PLAYER_INVENTORY` (`CONTAINER_SET_SLOT` before 1.21.2).
pub fn set_player_inventory_packet_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    if version >= JavaMinecraftVersion::V_1_21_2 {
        let id = play::SET_PLAYER_INVENTORY.to_id(version);
        let mut out = Vec::new();
        out.write_var_int(&payload.get_var_int().ok()?).ok()?;
        write_item(&mut payload, version, &mut out)?;
        return (id != -1).then_some((id, out));
    }
    let inv_slot = payload.get_var_int().ok()?.0;
    if !(0..=40).contains(&inv_slot) {
        return None;
    }
    let id = play::CONTAINER_SET_SLOT.to_id(version);
    if id == -1 {
        return None;
    }
    let mut out = Vec::new();
    if version < JavaMinecraftVersion::V_1_9 {
        let container_slot = match inv_slot {
            0..=8 => inv_slot + 36,
            9..=35 => inv_slot,
            36..=39 => 8 - (inv_slot - 36),
            _ => return None, // no offhand before 1.9
        };
        out.write_u8(0).ok()?;
        out.write_i16_be(container_slot as i16).ok()?;
    } else {
        out.write_u8(0xFE).ok()?; // window -2 (direct player inventory)
        if ContainerFormat::of(version) >= ContainerFormat::V1_17_1 {
            out.write_var_int(&VarInt(0)).ok()?;
        }
        out.write_i16_be(inv_slot as i16).ok()?;
    }
    write_item(&mut payload, version, &mut out)?;
    Some((id, out))
}

const CHEST_SLOT: i8 = 4;
/// Horse armor, llama carpets and wolf armor. A slot since 1.20.5.
pub const BODY_SLOT: i8 = 6;
/// A slot since 1.21.5.
pub const SADDLE_SLOT: i8 = 7;

fn valid_equipment_slot(slot: i8, version: JavaMinecraftVersion) -> bool {
    if version < JavaMinecraftVersion::V_1_9 {
        matches!(slot, 0 | 2..=5)
    } else if version < JavaMinecraftVersion::V_1_20_5 {
        slot <= 5
    } else if version < JavaMinecraftVersion::V_1_21_5 {
        slot <= BODY_SLOT
    } else {
        slot <= SADDLE_SLOT
    }
}

/// The entity and the items by slot of a current `SET_EQUIPMENT`.
pub fn read_equipment(mut payload: &[u8]) -> Option<(VarInt, Vec<(i8, ItemStack)>)> {
    let entity_id = payload.get_var_int().ok()?;
    let mut entries = Vec::new();
    loop {
        let raw_slot = payload.get_u8().ok()?;
        entries.push(((raw_slot & 0x7F) as i8, read_item(&mut payload)?));
        if raw_slot & 0x80 == 0 {
            return Some((entity_id, entries));
        }
    }
}

/// `SET_EQUIPMENT`, one packet for each slot before 1.16. Slots the client lacks are dropped, see
/// [`entity_data_from_equipment`](super::entity_data::entity_data_from_equipment) for some of them.
pub fn set_equipment_from_current(
    payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &KnownEntities,
) -> Option<Vec<Vec<u8>>> {
    let format = EquipmentFormat::of(version);
    let (entity_id, mut entries) = read_equipment(payload)?;
    // Horses wore their armor on the chest
    if (JavaMinecraftVersion::V_1_14..JavaMinecraftVersion::V_1_20_5).contains(&version)
        && entities
            .get(entity_id.0)
            .is_some_and(|entity| entity.id == EntityType::HORSE.id)
    {
        for (slot, _) in &mut entries {
            if *slot == BODY_SLOT {
                *slot = CHEST_SLOT;
            }
        }
    }
    entries.retain(|(slot, _)| valid_equipment_slot(*slot, version));

    if format < EquipmentFormat::V1_16 {
        return entries
            .iter()
            .map(|(slot, item)| {
                let mut out = Vec::new();
                if format == EquipmentFormat::V1_7 {
                    out.write_i32_be(entity_id.0).ok()?;
                } else {
                    out.write_var_int(&entity_id).ok()?;
                }
                let slot = slot_to_version(*slot, &version);
                if format == EquipmentFormat::V1_9 {
                    out.write_var_int(&VarInt(i32::from(slot))).ok()?;
                } else {
                    out.write_i16_be(i16::from(slot)).ok()?;
                }
                write_item_for_version(item, version, &mut out).ok()?;
                Some(out)
            })
            .collect();
    }

    let Some(last) = entries.len().checked_sub(1) else {
        return Some(Vec::new());
    };
    let mut out = Vec::new();
    out.write_var_int(&entity_id).ok()?;
    for (i, (slot, item)) in entries.iter().enumerate() {
        let more = i < last;
        out.write_i8(if more { *slot | i8::MIN } else { *slot })
            .ok()?;
        write_item_for_version(item, version, &mut out).ok()?;
    }
    Some(vec![out])
}

/// 26.4 component id of a client one, `None` when 26.4 has no such component.
fn component_id_to_current(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
) -> Option<Option<VarInt>> {
    let id = read.get_var_int().ok()?.0;
    let mapped = remap_data_component_type_id_from_version(id as u32, version);
    Some((mapped != 0 || id == 0).then_some(VarInt(mapped as i32)))
}

fn item_id_to_current(read: &mut &[u8], version: JavaMinecraftVersion) -> Option<u16> {
    let id = read.get_var_int().ok()?.0;
    Some(remap_item_id_from_version(u16::try_from(id).ok()?, version))
}

/// A client component, as 26.4 knows it.
enum ClientComponent {
    Current(DataComponent),
    /// Part of the tooltip display since 1.21.5.
    HideTooltip,
    /// Part of the tooltip display since 1.21.5.
    HideAdditionalTooltip,
    /// 26.4 has no such component.
    Unknown,
}

fn read_client_component(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
) -> Option<ClientComponent> {
    let id = read.get_var_int().ok()?.0;
    match hide_tooltip_ids(version) {
        Some((hide, _)) if id == hide => return Some(ClientComponent::HideTooltip),
        Some((_, additional)) if id == additional => {
            return Some(ClientComponent::HideAdditionalTooltip);
        }
        _ => {}
    }
    let mapped = remap_data_component_type_id_from_version(id as u32, version);
    let component = (mapped != 0 || id == 0)
        .then(|| DataComponent::try_from_id(u8::try_from(mapped).ok()?))
        .flatten();
    Some(component.map_or(ClientComponent::Unknown, ClientComponent::Current))
}

/// A client's component patch as 26.3's. Only `top_level` stacks carry component lengths in 26.3,
/// and from the client since 1.21.5. `item` becomes the one the client got another item for.
fn patch_to_current(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
    top_level: bool,
    depth: u8,
    item: &mut u16,
    out: &mut Vec<u8>,
) -> Option<()> {
    let delimited = top_level && ClientItemFormat::of(version) == ClientItemFormat::V1_21_5;
    let added = read.get_var_int().ok()?.0;
    let removed = read.get_var_int().ok()?.0;
    let mut tooltip = Tooltip::default();
    let mut components = Vec::new();
    for _ in 0..added {
        let component = read_client_component(read, version)?;
        let mut data;
        let payload: &mut &[u8] = if delimited {
            let len = usize::try_from(read.get_var_int().ok()?.0).ok()?;
            let rest;
            (data, rest) = read.split_at_checked(len)?;
            *read = rest;
            &mut data
        } else {
            &mut *read
        };
        match component {
            ClientComponent::Current(id) => {
                let converted = component::convert(
                    id,
                    payload,
                    version,
                    CURRENT_MC_VERSION,
                    &mut tooltip,
                    depth,
                );
                let out = match converted {
                    Some(Some(out)) => out,
                    // Without a length its end is unknown
                    None if !delimited => return None,
                    _ => continue,
                };
                if id == DataComponent::ItemName
                    && let Some(original) = substituted_item(*item, &out, version)
                {
                    *item = original;
                    continue;
                }
                components.push((id, out));
            }
            ClientComponent::HideTooltip => tooltip.hide = true,
            ClientComponent::HideAdditionalTooltip => {
                tooltip.hide_additional();
            }
            // Without a length its end is unknown
            ClientComponent::Unknown if !delimited => return None,
            ClientComponent::Unknown => {}
        }
    }
    if tooltip.hide || !tooltip.hidden.is_empty() {
        let mut payload = Vec::new();
        payload.write_bool(true).ok()?; // split lines, as before 26.4
        payload.write_bool(tooltip.hide).ok()?;
        payload
            .write_var_int(&VarInt(tooltip.hidden.len() as i32))
            .ok()?;
        for id in tooltip.hidden {
            payload.write_var_int(&VarInt(i32::from(id.to_id()))).ok()?;
        }
        components.push((DataComponent::TooltipDisplay, payload));
    }
    let mut removed_ids = Vec::new();
    for _ in 0..removed {
        if let ClientComponent::Current(id) = read_client_component(read, version)? {
            removed_ids.push(id);
        }
    }

    out.write_var_int(&VarInt(components.len() as i32)).ok()?;
    out.write_var_int(&VarInt(removed_ids.len() as i32)).ok()?;
    for (id, payload) in components {
        out.write_var_int(&VarInt(i32::from(id.to_id()))).ok()?;
        if top_level {
            out.write_var_int(&VarInt(payload.len() as i32)).ok()?;
        }
        out.extend_from_slice(&payload);
    }
    for id in removed_ids {
        out.write_var_int(&VarInt(i32::from(id.to_id()))).ok()?;
    }
    Some(())
}

/// An optional stack with length-prefixed components (unprefixed before 1.21.5), as 26.4's ids
/// and payloads.
fn untrusted_item_to_current(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let count = read.get_var_int().ok()?;
    out.write_var_int(&count).ok()?;
    if count.0 <= 0 {
        return Some(());
    }
    let mut id = item_id_to_current(read, version)?;
    let mut patch = Vec::new();
    patch_to_current(read, version, true, 0, &mut id, &mut patch)?;
    out.write_var_int(&VarInt(i32::from(id))).ok()?;
    out.extend_from_slice(&patch);
    Some(())
}

/// How deep stacks can be inside each other, as in core's decoder.
const MAX_NESTED_ITEMS: u8 = 16;

/// A stack inside a component as 26.4's `ItemStackTemplate`, its components without length.
pub fn nested_item_to_current(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
    depth: u8,
    out: &mut Vec<u8>,
) -> Option<()> {
    if depth >= MAX_NESTED_ITEMS {
        return None;
    }
    let count = if NestedItemFormat::of(version) == NestedItemFormat::V1_20_5 {
        Some(read.get_var_int().ok()?)
    } else {
        None
    };
    let mut id = item_id_to_current(read, version)?;
    let count = match count {
        Some(count) => count,
        None => read.get_var_int().ok()?,
    };
    let mut patch = Vec::new();
    patch_to_current(read, version, false, depth + 1, &mut id, &mut patch)?;
    out.write_var_int(&VarInt(i32::from(id))).ok()?;
    out.write_var_int(&count).ok()?;
    out.extend_from_slice(&patch);
    Some(())
}

/// An optional hashed stack, as 26.4's ids.
fn hashed_item_to_current(
    read: &mut &[u8],
    version: JavaMinecraftVersion,
    out: &mut Vec<u8>,
) -> Option<()> {
    let present = read.get_bool().ok()?;
    out.write_bool(present).ok()?;
    if !present {
        return Some(());
    }
    let id = item_id_to_current(read, version)?;
    out.write_var_int(&VarInt(i32::from(id))).ok()?;
    out.write_var_int(&read.get_var_int().ok()?).ok()?;
    let mut added = Vec::new();
    for _ in 0..read.get_var_int().ok()?.0 {
        let id = component_id_to_current(read, version)?;
        let hash = read.get_i32_be().ok()?;
        added.extend(id.map(|id| (id, hash)));
    }
    let mut removed = Vec::new();
    for _ in 0..read.get_var_int().ok()?.0 {
        removed.extend(component_id_to_current(read, version)?);
    }
    out.write_var_int(&VarInt(added.len() as i32)).ok()?;
    for (id, hash) in added {
        out.write_var_int(&id).ok()?;
        out.write_i32_be(hash).ok()?;
    }
    out.write_var_int(&VarInt(removed.len() as i32)).ok()?;
    for id in removed {
        out.write_var_int(&id).ok()?;
    }
    Some(())
}

/// `SET_CREATIVE_MODE_SLOT`. `None` drops it, so no item with the client's id gets stored.
pub fn creative_slot_to_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.write_i16_be(payload.get_i16_be().ok()?).ok()?;
    if ItemFormat::of(version) == ItemFormat::V1_20_5 {
        untrusted_item_to_current(&mut payload, version, &mut out)?;
        // Left over bytes mean a component was misread
        if !payload.is_empty() {
            return None;
        }
    } else {
        write_untrusted(&read_legacy_item(&mut payload, version)?, &mut out)?;
    }
    Some(out)
}

/// `CONTAINER_CLICK`. `None` drops it.
pub fn container_click_to_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<Vec<u8>> {
    if ClientItemFormat::of(version) == ClientItemFormat::Legacy {
        return legacy_click_to_current(payload, version);
    }
    let mut out = Vec::new();
    out.write_var_int(&payload.get_var_int().ok()?).ok()?; // container
    out.write_var_int(&payload.get_var_int().ok()?).ok()?; // state id
    out.write_i16_be(payload.get_i16_be().ok()?).ok()?; // slot
    out.write_i8(payload.get_i8().ok()?).ok()?; // button
    out.write_var_int(&payload.get_var_int().ok()?).ok()?; // input
    let changed = payload.get_var_int().ok()?;
    out.write_var_int(&changed).ok()?;
    for _ in 0..changed.0 {
        out.write_i16_be(payload.get_i16_be().ok()?).ok()?;
        hashed_item_to_current(&mut payload, version, &mut out)?;
    }
    hashed_item_to_current(&mut payload, version, &mut out)?;
    Some(out)
}

/// Clients before 1.17 number their clicks, and get the number back once the server handles the
/// click. A rejected click would be undone, but the server resends the container instead.
pub fn click_answer(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<(i32, Vec<u8>)> {
    if ClickFormat::of(version) >= ClickFormat::V1_17 {
        return None;
    }
    let container = payload.get_u8().ok()?;
    payload.get_i16_be().ok()?; // slot
    payload.get_i8().ok()?; // button
    let action = payload.get_i16_be().ok()?;
    let mut out = Vec::new();
    out.write_u8(container).ok()?;
    out.write_i16_be(action).ok()?;
    out.write_bool(true).ok()?; // accepted
    Some((play::WINDOW_CONFIRMATION.to_id(version), out))
}

/// `CONTAINER_CLICK` before 1.21.5. The server replays the click itself; the stacks only sync it,
/// so unreadable or missing ones are sent empty and the server corrects the client.
fn legacy_click_to_current(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    let format = ClickFormat::of(version);
    let container = payload.get_container_id_legacy(&version).ok()?;
    // A wrong state id makes the server resend the whole container
    let state_id = if format >= ClickFormat::V1_17_1 {
        payload.get_var_int().ok()?
    } else {
        VarInt(-1)
    };
    let slot = payload.get_i16_be().ok()?;
    let button = payload.get_i8().ok()?;
    if format < ClickFormat::V1_17 {
        payload.get_i16_be().ok()?; // action number
    }
    let mode = if format >= ClickFormat::V1_9 {
        payload.get_var_int().ok()?
    } else {
        VarInt(i32::from(payload.get_i8().ok()?))
    };

    let mut stacks = Vec::new();
    let mut carried = ClientItem::Empty;
    if format >= ClickFormat::V1_17 {
        let read_stacks = |payload: &mut &[u8]| -> Option<(Vec<(i16, ClientItem)>, ClientItem)> {
            let count = payload.get_var_int().ok()?.0;
            let mut changed = Vec::new();
            for _ in 0..count {
                let slot = payload.get_i16_be().ok()?;
                changed.push((slot, read_legacy_item(payload, version)?));
            }
            Some((changed, read_legacy_item(payload, version)?))
        };
        if let Some((changed, item)) = read_stacks(&mut payload) {
            stacks = changed;
            carried = item;
        }
    }

    let mut out = Vec::new();
    out.write_var_int(&container).ok()?;
    out.write_var_int(&state_id).ok()?;
    out.write_i16_be(slot).ok()?;
    out.write_i8(button).ok()?;
    out.write_var_int(&mode).ok()?;
    out.write_var_int(&VarInt(stacks.len() as i32)).ok()?;
    for (slot, item) in &stacks {
        out.write_i16_be(*slot).ok()?;
        write_hashed(item, &mut out)?;
    }
    write_hashed(&carried, &mut out)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use puffkin_data::item::Item;
    use puffkin_protocol::{ClientPacket, java::client::play::CSetContainerSlot};

    use crate::remap::item_id_remap::remap_item_id_for_version;

    use super::*;

    const V1_21_11: JavaMinecraftVersion = JavaMinecraftVersion::V_1_21_11;

    #[test]
    fn slot_item_gets_the_client_id() {
        let stack = ItemStackSerializer::from(ItemStack::new(3, &Item::DIRT));
        let mut current = Vec::new();
        CSetContainerSlot::new(0, 5, 36, &stack)
            .write_packet_data(&mut current, &puffkin_data::packet::CURRENT_MC_VERSION)
            .unwrap();

        let dirt = remap_item_id_for_version(Item::DIRT.id, V1_21_11);
        assert_eq!(dirt, 28);
        let mut expected = Vec::new();
        expected.write_var_int(&VarInt(0)).unwrap();
        expected.write_var_int(&VarInt(5)).unwrap();
        expected.write_i16_be(36).unwrap();
        // count, id, no components
        expected.extend_from_slice(&[3, dirt as u8, 0, 0]);
        assert_eq!(
            container_set_slot_from_current(&current, V1_21_11),
            Some(expected)
        );
    }

    #[test]
    fn every_armor_piece_is_a_packet_before_1_16() {
        // Main hand, off hand and head of entity 7
        let mut current = vec![7];
        for (slot, item) in [(0x80, &Item::STONE), (0x81, &Item::DIRT), (5, &Item::STONE)] {
            current.push(slot);
            current.push(1);
            current.write_var_int(&VarInt(i32::from(item.id))).unwrap();
            current.extend([0, 0]);
        }
        let stone = |head: &[u8], end: &[u8]| [head, &[0, 1, 1, 0, 0][..], end].concat();

        let v1_8 = set_equipment_from_current(
            &current,
            JavaMinecraftVersion::V_1_8,
            &KnownEntities::default(),
        )
        .unwrap();
        // i16 slots, no off hand
        assert_eq!(v1_8, [stone(&[7, 0, 0], &[0]), stone(&[7, 0, 4], &[0])]);
        let v1_12 = set_equipment_from_current(
            &current,
            JavaMinecraftVersion::V_1_12_2,
            &KnownEntities::default(),
        )
        .unwrap();
        assert_eq!(v1_12.len(), 3);
        assert_eq!(v1_12[0], stone(&[7, 0], &[0]));
        assert_eq!(v1_12[2], stone(&[7, 5], &[0]));
        let v1_16 = set_equipment_from_current(
            &current,
            JavaMinecraftVersion::V_1_16,
            &KnownEntities::default(),
        )
        .unwrap();
        assert_eq!(v1_16.len(), 1);
    }

    #[test]
    fn the_cursor_item_is_a_packet_before_1_17_1() {
        // Window 0, state 9, one empty slot, dirt on the cursor
        let mut current = vec![0, 9, 1, 0, 1];
        current
            .write_var_int(&VarInt(i32::from(Item::DIRT.id)))
            .unwrap();
        current.extend([0, 0]);

        let version = JavaMinecraftVersion::V_1_16_4;
        let id = play::CONTAINER_SET_SLOT.to_id(version);
        let dirt = remap_item_id_for_version(Item::DIRT.id, version);
        assert_eq!(
            cursor_item_from_content(&current, version),
            Some((id, vec![0xFF, 0xFF, 0xFF, 1, dirt as u8, 1, 0]))
        );
    }

    #[test]
    fn horses_wear_armor_on_the_chest_before_1_20_5() {
        let mut current = vec![7, BODY_SLOT as u8, 1];
        current
            .write_var_int(&VarInt(i32::from(Item::IRON_HORSE_ARMOR.id)))
            .unwrap();
        current.extend([0, 0]);
        let mut entities = KnownEntities::default();
        entities.insert(7, EntityType::HORSE.id);

        let slot = |version| {
            let packets = set_equipment_from_current(&current, version, &entities).unwrap();
            packets.first().map(|packet| packet[1])
        };
        assert_eq!(slot(JavaMinecraftVersion::V_1_13_2), None);
        assert_eq!(slot(JavaMinecraftVersion::V_1_20_3), Some(CHEST_SLOT as u8));
        assert_eq!(slot(JavaMinecraftVersion::V_1_20_5), Some(BODY_SLOT as u8));
    }

    #[test]
    fn creative_slot_gets_the_current_id() {
        let mut client = Vec::new();
        client.write_i16_be(36).unwrap();
        client.extend_from_slice(&[1, 28, 0, 0]);
        let out = creative_slot_to_current(&client, V1_21_11).unwrap();
        let mut read = &out[2..];
        assert_eq!(read.get_var_int().unwrap(), VarInt(1));
        assert_eq!(
            read.get_var_int().unwrap(),
            VarInt(i32::from(Item::DIRT.id))
        );
    }

    #[test]
    fn creative_slot_restores_a_substituted_item() {
        use crate::translate::item::write_item_for_version;

        let version = JavaMinecraftVersion::V_1_21_7;
        let mut stack = Vec::new();
        write_item_for_version(&ItemStack::new(1, &Item::COPPER_AXE), version, &mut stack).unwrap();
        // Clients prefix the one component with its length: count, id, added and removed first
        let (head, component) = stack.split_at(5);
        let mut client = vec![0, 36];
        client.extend_from_slice(head);
        client.extend_from_slice(&component[..1]);
        client
            .write_var_int(&VarInt(component.len() as i32 - 1))
            .unwrap();
        client.extend_from_slice(&component[1..]);

        let out = creative_slot_to_current(&client, version).unwrap();
        let mut expected = vec![0, 36, 1];
        expected
            .write_var_int(&VarInt(i32::from(Item::COPPER_AXE.id)))
            .unwrap();
        expected.extend([0, 0]);
        assert_eq!(out, expected);
    }

    #[test]
    fn creative_bundle_items_become_templates() {
        use crate::remap::data_component_type_id_remap::remap_data_component_type_id_for_version;
        let client_component = |id: DataComponent| {
            remap_data_component_type_id_for_version(u32::from(id.to_id()), V1_21_11) as i32
        };
        let client_item = |item: &Item| i32::from(remap_item_id_for_version(item.id, V1_21_11));
        let var_ints = |values: &[i32]| {
            let mut out = Vec::new();
            for &value in values {
                out.write_var_int(&VarInt(value)).unwrap();
            }
            out
        };

        // One dirt as count, id, no components
        let client_payload = var_ints(&[1, 2, client_item(&Item::DIRT), 0, 0]);
        let mut client = vec![0, 36];
        client.extend(var_ints(&[
            1,
            client_item(&Item::BUNDLE),
            1,
            0,
            client_component(DataComponent::BundleContents),
            client_payload.len() as i32,
        ]));
        client.extend(client_payload);

        // The same dirt as id, count, no components
        let payload = var_ints(&[1, i32::from(Item::DIRT.id), 2, 0, 0]);
        let mut expected = vec![0, 36];
        expected.extend(var_ints(&[
            1,
            i32::from(Item::BUNDLE.id),
            1,
            0,
            i32::from(DataComponent::BundleContents.to_id()),
            payload.len() as i32,
        ]));
        expected.extend(payload);
        assert_eq!(creative_slot_to_current(&client, V1_21_11), Some(expected));
    }

    /// 26.4 untrusted stack: count, id, no components.
    fn current_untrusted(count: u8, id: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.write_var_int(&VarInt(i32::from(count))).unwrap();
        out.write_var_int(&VarInt(i32::from(id))).unwrap();
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn legacy_creative_slot_gets_the_current_id() {
        // 1.20: present, id, count, named NBT with a damage entry
        let version = JavaMinecraftVersion::V_1_20;
        let mut client = Vec::new();
        client.write_i16_be(36).unwrap();
        client.write_bool(true).unwrap();
        client
            .write_var_int(&VarInt(i32::from(remap_item_id_for_version(
                Item::DIRT.id,
                version,
            ))))
            .unwrap();
        client.write_i8(2).unwrap();
        client.extend_from_slice(&[
            10, 0, 0, 3, 0, 6, b'D', b'a', b'm', b'a', b'g', b'e', 0, 0, 0, 1, 0,
        ]);
        let mut expected = vec![0, 36];
        expected.extend(current_untrusted(2, Item::DIRT.id));
        assert_eq!(creative_slot_to_current(&client, version), Some(expected));
    }

    /// Eggs the client has and eggs it only knows by name, both moved in creative.
    #[test]
    fn creative_slots_keep_spawn_eggs() {
        for version in [
            JavaMinecraftVersion::V_1_7_6,
            JavaMinecraftVersion::V_1_8,
            JavaMinecraftVersion::V_1_9_3,
            JavaMinecraftVersion::V_1_12_2,
            JavaMinecraftVersion::V_1_13,
        ] {
            for egg in [&Item::SHEEP_SPAWN_EGG, &Item::WARDEN_SPAWN_EGG] {
                let mut client = vec![0, 36];
                write_item_for_version(&ItemStack::new(1, egg), version, &mut client).unwrap();
                let mut expected = vec![0, 36];
                expected.extend(current_untrusted(1, egg.id));
                assert_eq!(
                    creative_slot_to_current(&client, version),
                    Some(expected),
                    "{} {version}",
                    egg.registry_key
                );
            }
        }
        // As the 1.8 creative menu sends a sheep egg
        let client = [0, 36, 1, 127, 1, 0, 91, 0];
        let mut expected = vec![0, 36];
        expected.extend(current_untrusted(1, Item::SHEEP_SPAWN_EGG.id));
        assert_eq!(
            creative_slot_to_current(&client, JavaMinecraftVersion::V_1_8),
            Some(expected)
        );
    }

    /// What the client got is what it sends back when it moves the item in creative.
    #[test]
    fn creative_slots_keep_names_and_lore_before_1_20_5() {
        use puffkin_data::data_component_impl::LoreImpl;
        use puffkin_util::text::TextComponent;

        let axe = ItemStack::new(1, &Item::COPPER_AXE);
        let mut named = axe.clone();
        named.set_custom_name("Holz".to_string());
        named.set_data_component(LoreImpl {
            lines: vec![TextComponent::text("alt")],
        });
        for version in [
            JavaMinecraftVersion::V_1_7_6,
            JavaMinecraftVersion::V_1_9_3,
            JavaMinecraftVersion::V_1_12_2,
            JavaMinecraftVersion::V_1_13,
            JavaMinecraftVersion::V_1_16_4,
            JavaMinecraftVersion::V_1_20_3,
        ] {
            let creative = |stack: &ItemStack| {
                let mut client = vec![0, 36];
                write_item_for_version(stack, version, &mut client).unwrap();
                creative_slot_to_current(&client, version).unwrap()
            };
            let mut expected = vec![0, 36];
            expected.extend(current_untrusted(1, Item::COPPER_AXE.id));
            assert_eq!(creative(&axe), expected, "{version}");

            let out = creative(&named);
            let stack = ItemStackSerializer::read_untrusted_with_version(
                &mut &out[2..],
                &puffkin_data::packet::CURRENT_MC_VERSION,
            )
            .unwrap()
            .to_stack();
            assert_eq!(stack.item.id, Item::COPPER_AXE.id, "{version}");
            assert_eq!(stack.get_hover_name(), "Holz", "{version}");
            let lore = stack.get_data_component::<LoreImpl>().unwrap();
            assert_eq!(lore.lines, [TextComponent::text("alt")], "{version}");
        }
    }

    #[test]
    fn creative_slot_reads_unsized_components() {
        let version = JavaMinecraftVersion::V_1_21_4;
        let dirt = remap_item_id_for_version(Item::DIRT.id, version);
        let creative = |components: &[u8]| {
            let mut client = vec![0, 36, 1];
            client.write_var_int(&VarInt(i32::from(dirt))).unwrap();
            client.extend_from_slice(components);
            creative_slot_to_current(&client, version)
        };
        let expected = |components: &[u8]| {
            let mut out = vec![0, 36, 1];
            out.write_var_int(&VarInt(i32::from(Item::DIRT.id)))
                .unwrap();
            out.extend_from_slice(components);
            Some(out)
        };

        // Max stack size 5, which has no length before 1.21.5 but one in 26.3
        assert_eq!(creative(&[1, 0, 1, 5]), expected(&[1, 0, 1, 1, 5]));
        // Stored enchantments hidden from the tooltip, hide tooltip
        assert_eq!(
            creative(&[2, 0, 33, 1, 0, 3, 0, 16]),
            expected(&[2, 0, 46, 3, 1, 0, 3, 18, 4, 1, 1, 1, 46])
        );
        // An enchantment effect 26.4 does not know ends the stack there
        assert_eq!(creative(&[1, 0, 200, 1, 0]), None);
        // Bytes left over after the stack
        assert_eq!(creative(&[1, 0, 1, 5, 0]), None);
    }

    #[test]
    fn creative_custom_model_data_becomes_a_float() {
        let version = JavaMinecraftVersion::V_1_21;
        let dirt = remap_item_id_for_version(Item::DIRT.id, version);
        let mut client = vec![0, 36, 1];
        client.write_var_int(&VarInt(i32::from(dirt))).unwrap();
        client.extend_from_slice(&[1, 0, 13, 7]);

        let mut expected = vec![0, 36, 1];
        expected
            .write_var_int(&VarInt(i32::from(Item::DIRT.id)))
            .unwrap();
        expected.extend_from_slice(&[1, 0, 17, 8, 1]);
        expected.extend_from_slice(&7.0f32.to_be_bytes());
        expected.extend_from_slice(&[0, 0, 0]);
        assert_eq!(creative_slot_to_current(&client, version), Some(expected));
    }

    #[test]
    fn legacy_clicks_become_26_3_clicks() {
        let version = JavaMinecraftVersion::V_1_21_4;
        let dirt = remap_item_id_for_version(Item::DIRT.id, version);
        // container, state id, slot, button, click type, one changed slot, carried
        let mut client = vec![0, 7, 0, 36, 0, 0, 1, 0, 36];
        client.extend(current_untrusted(1, dirt));
        client.push(0);
        let mut expected = vec![0, 7, 0, 36, 0, 0, 1, 0, 36, 1];
        expected
            .write_var_int(&VarInt(i32::from(Item::DIRT.id)))
            .unwrap();
        expected.extend_from_slice(&[1, 0, 0, 0]);
        assert_eq!(container_click_to_current(&client, version), Some(expected));

        // 1.16: action number, the clicked item and no state id
        let version = JavaMinecraftVersion::V_1_16;
        let client = [1, 0, 36, 0, 0, 5, 0, 0];
        let mut expected = vec![1];
        expected.write_var_int(&VarInt(-1)).unwrap();
        expected.extend_from_slice(&[0, 36, 0, 0, 0, 0]);
        assert_eq!(container_click_to_current(&client, version), Some(expected));
        assert_eq!(click_answer(&client, version), Some((18, vec![1, 0, 5, 1])));
    }
}
