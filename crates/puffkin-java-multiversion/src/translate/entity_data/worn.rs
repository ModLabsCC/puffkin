//! What animals wear. Saddles, the carpets of llamas and horse armor were entity data before they
//! became equipment, and older clients only let players ride animals that have the saddle there.

use puffkin_data::{item::Item, item_stack::ItemStack, meta_data_type::MetaDataType, tracked_data};
use puffkin_protocol::{VarInt, ser::NetworkWriteExt};
use puffkin_util::version::JavaMinecraftVersion;

use super::{
    older::{OlderField, Value, end, older_fields, write_older_field},
    set_entity_data_from_current, write_entity_id,
};
use crate::remap::item_id_remap::remap_item_id_for_version;
use crate::translate::{
    inventory::{BODY_SLOT, SADDLE_SLOT, read_equipment},
    known_entities::KnownEntities,
};

/// The bit of a saddle in the flags of a horse until 1.21.4.
pub const SADDLED: u8 = 0x04;

/// Whether the saddle of this entity is one of its flags.
pub fn is_horse(entity: &str) -> bool {
    matches!(
        entity,
        "camel"
            | "camel_husk"
            | "donkey"
            | "horse"
            | "llama"
            | "mule"
            | "skeleton_horse"
            | "trader_llama"
            | "zombie_horse"
    )
}

/// `SET_ENTITY_DATA` packets for what `SET_EQUIPMENT` puts on an animal.
pub fn entity_data_from_equipment(
    payload: &[u8],
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<Vec<u8>>> {
    let (entity_id, equipment) = read_equipment(payload)?;
    let entity = entities.get(entity_id.0)?.resource_name;

    let mut packets = Vec::new();
    for (slot, item) in &equipment {
        if *slot == SADDLE_SLOT && is_horse(entity) {
            packets.extend(saddle_horse(entity_id, !item.is_empty(), version, entities));
            continue;
        }
        for &(_, field, id, kind) in older_fields(entity, version) {
            let Some(value) = worn_value(field, *slot, item, version) else {
                continue;
            };
            let mut out = Vec::new();
            write_entity_id(&entity_id, version, &mut out)?;
            write_older_field(id, kind, &Value::Number(value), version, &mut out)?;
            out.push(end(version));
            packets.push(out);
        }
    }
    Some(packets)
}

/// The flags of a horse whose saddle changed.
fn saddle_horse(
    entity_id: VarInt,
    saddled: bool,
    version: JavaMinecraftVersion,
    entities: &mut KnownEntities,
) -> Option<Vec<u8>> {
    let horse = entities.get_mut(entity_id.0)?;
    let added_flags = if saddled { SADDLED } else { 0 };
    if horse.added_flags == added_flags {
        return None;
    }
    horse.added_flags = added_flags;

    let mut current = Vec::new();
    current.write_var_int(&entity_id).ok()?;
    current.push(tracked_data::horse::DATA_ID_FLAGS.id.0);
    current.write_var_int(&VarInt(MetaDataType::BYTE.id)).ok()?;
    current.extend([horse.flags, u8::MAX]);
    set_entity_data_from_current(&current, version, entities)
}

/// The value of a field for the item in this slot.
fn worn_value(
    field: OlderField,
    slot: i8,
    item: &ItemStack,
    version: JavaMinecraftVersion,
) -> Option<i32> {
    match (field, slot) {
        (OlderField::Saddle, SADDLE_SLOT) => Some(i32::from(!item.is_empty())),
        (OlderField::Carpet, BODY_SLOT) => Some(carpet_color(item.item)),
        (OlderField::HorseArmor, BODY_SLOT) => Some(armor_type(item, version)),
        _ => None,
    }
}

/// The color of a carpet, white being 0, and -1 for everything else.
fn carpet_color(item: &Item) -> i32 {
    if (Item::WHITE_CARPET.id..=Item::BLACK_CARPET.id).contains(&item.id) {
        i32::from(item.id - Item::WHITE_CARPET.id)
    } else {
        -1
    }
}

/// `HorseArmorType` of the armor the client sees instead of this one.
fn armor_type(item: &ItemStack, version: JavaMinecraftVersion) -> i32 {
    let types = [
        &Item::IRON_HORSE_ARMOR,
        &Item::GOLDEN_HORSE_ARMOR,
        &Item::DIAMOND_HORSE_ARMOR,
    ];
    let shown = |item: &Item| remap_item_id_for_version(item.id, version);
    if item.is_empty() {
        return 0;
    }
    types
        .iter()
        .position(|armor| shown(armor) == shown(item.item))
        .map_or(0, |i| i as i32 + 1)
}

#[cfg(test)]
mod tests {
    use puffkin_data::entity::EntityType;
    use puffkin_protocol::codec::item_stack_seralizer::ItemStackSerializer;
    use puffkin_protocol::{ClientPacket, java::client::play::CSetEquipment};

    use super::*;

    type V = JavaMinecraftVersion;

    const ANIMAL: i32 = 7;

    fn known(entity: &EntityType) -> KnownEntities {
        let mut entities = KnownEntities::default();
        entities.insert(ANIMAL, entity.id);
        entities
    }

    /// The entity data for an item in a slot, without the entity id.
    fn worn(entities: &mut KnownEntities, slot: i8, item: ItemStack, version: V) -> Vec<Vec<u8>> {
        let equipment = vec![(slot, ItemStackSerializer::from(item))];
        let mut current = Vec::new();
        CSetEquipment::new(VarInt(ANIMAL), equipment)
            .write_packet_data(&mut current, &puffkin_data::packet::CURRENT_MC_VERSION)
            .unwrap();
        entity_data_from_equipment(&current, version, entities)
            .unwrap()
            .into_iter()
            .map(|packet| packet[if version < V::V_1_8 { 4 } else { 1 }..].to_vec())
            .collect()
    }

    fn one(item: &'static Item) -> ItemStack {
        ItemStack::new(1, item)
    }

    #[test]
    fn a_saddle_is_one_of_the_flags_of_a_horse_before_1_21_5() {
        const TAMED: u8 = 0x02;
        let mut horse = known(&EntityType::HORSE);
        let flags = |flags| {
            let index = tracked_data::horse::DATA_ID_FLAGS.id.0;
            vec![ANIMAL as u8, index, 0, flags, u8::MAX]
        };
        let v = V::V_1_21_4;
        set_entity_data_from_current(&flags(TAMED), v, &mut horse).unwrap();

        let saddle = worn(&mut horse, SADDLE_SLOT, one(&Item::SADDLE), v);
        assert_eq!(saddle, [[17, 0, TAMED | SADDLED, u8::MAX]]);
        // It stays when other flags change
        let changed = set_entity_data_from_current(&flags(0), v, &mut horse).unwrap();
        assert_eq!(changed[1..], [17, 0, SADDLED, u8::MAX]);
        let taken = worn(&mut horse, SADDLE_SLOT, ItemStack::EMPTY.clone(), v);
        assert_eq!(taken, [[17, 0, 0, u8::MAX]]);
    }

    #[test]
    fn pigs_llamas_and_armor_have_their_own_fields() {
        let mut pig = known(&EntityType::PIG);
        let mut saddle = |version| worn(&mut pig, SADDLE_SLOT, one(&Item::SADDLE), version);
        assert_eq!(saddle(V::V_1_7_6), [[16, 1, 0x7F]]);
        assert_eq!(saddle(V::V_1_12_2), [[13, 6, 1, u8::MAX]]);
        assert_eq!(saddle(V::V_1_21_4), [[17, 8, 1, u8::MAX]]);

        let mut llama = known(&EntityType::LLAMA);
        let mut carpet = |item, version| worn(&mut llama, BODY_SLOT, item, version);
        let red = carpet(one(&Item::RED_CARPET), V::V_1_20_3);
        assert_eq!(red, [[20, 1, 14, u8::MAX]]);
        let none = carpet(ItemStack::EMPTY.clone(), V::V_1_20_3);
        assert_eq!(none, [[20, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, u8::MAX]]);
        assert!(carpet(one(&Item::RED_CARPET), V::V_1_20_5).is_empty());

        let mut horse = known(&EntityType::HORSE);
        let mut armor = |version| {
            worn(
                &mut horse,
                BODY_SLOT,
                one(&Item::DIAMOND_HORSE_ARMOR),
                version,
            )
        };
        assert_eq!(armor(V::V_1_8), [[0x56, 0, 0, 0, 3, 0x7F]]);
        assert_eq!(armor(V::V_1_12_2), [[16, 1, 3, u8::MAX]]);
        assert!(armor(V::V_1_14).is_empty());
    }
}
