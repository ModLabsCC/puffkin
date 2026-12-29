//! COOLDOWN.

use puffkin_data::{item::Item, item_stack::ItemStack};
use puffkin_protocol::{
    VarInt,
    ser::{NetworkReadSliceExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::remap::item_id_remap::remap_item_id_for_version;
use crate::translate::item::damaged_item_id;

/// Cooldowns belong to a group since 1.21.2 and to an item before. Vanilla's groups are named
/// after their item.
pub fn cooldown_from_current(mut payload: &[u8], version: JavaMinecraftVersion) -> Option<Vec<u8>> {
    if version >= JavaMinecraftVersion::V_1_21_2 {
        return Some(payload.to_vec());
    }
    let item = Item::from_registry_key(payload.get_str_borrowed().ok()?)?.base();
    let item = if version < JavaMinecraftVersion::V_1_13 {
        damaged_item_id(item.id, version)?.0
    } else {
        remap_item_id_for_version(item.id, version)
    };
    if item == ItemStack::EMPTY.item.id {
        return None;
    }
    let mut out = Vec::new();
    out.write_var_int(&VarInt::from(item)).ok()?;
    out.extend_from_slice(payload);
    Some(out)
}

#[cfg(test)]
mod tests {
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::{ClientPacket, java::client::play::CItemCooldown};

    use super::*;

    #[test]
    fn groups_become_items_before_1_21_2() {
        let translate = |group: &str, version| {
            let mut current = Vec::new();
            CItemCooldown::new(group.to_string(), VarInt(20))
                .write_packet_data(&mut current, &CURRENT_MC_VERSION)
                .unwrap();
            cooldown_from_current(&current, version)
        };
        // 368, the ender pearl's number
        let pearl = "minecraft:ender_pearl";
        assert_eq!(
            translate(pearl, JavaMinecraftVersion::V_1_12_2),
            Some(vec![0xF0, 0x02, 20])
        );
        assert_eq!(translate("some:group", JavaMinecraftVersion::V_1_20), None);
    }
}
