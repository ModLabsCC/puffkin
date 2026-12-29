//! `MERCHANT_OFFERS`, a plugin message before 1.14.

use puffkin_data::{item::Item, item_stack::ItemStack};
use puffkin_protocol::{
    VarInt,
    codec::item_stack_seralizer::ItemStackSerializer,
    ser::{NetworkReadExt, NetworkWriteExt},
};
use puffkin_util::version::JavaMinecraftVersion;

use crate::legacy::ids::clientbound::play;
use crate::translate::item::{
    read_exact_components, write_cost_for_version, write_item_for_version,
};

eras! {
    pub enum TradeFormat {
        /// `MC|TrList` message without uses.
        V1_7 = V_1_7_2,
        /// `MC|TrList` message with uses.
        V1_8 = V_1_8,
        /// `minecraft:trader_list` message.
        V1_13 = V_1_13,
        /// A packet of its own, with prices, level and experience.
        V1_14 = V_1_14,
        /// Whether the villager restocks.
        V1_14_3 = V_1_14_3,
        /// Demand.
        V1_14_4 = V_1_14_4,
        /// Var int count, the second item without a present flag.
        V1_19 = V_1_19,
        /// Costs instead of items; same as 26.4.
        V1_20_5 = V_1_20_5,
    }
}

struct Trade {
    cost_a: ItemStack,
    result: ItemStack,
    cost_b: Option<ItemStack>,
    out_of_stock: bool,
    uses: i32,
    max_uses: i32,
    xp: i32,
    special_price: i32,
    price_multiplier: f32,
    demand: i32,
}

impl Trade {
    fn read(read: &mut &[u8]) -> Option<Self> {
        Some(Self {
            cost_a: read_cost(read)?,
            result: ItemStackSerializer::read(read).ok()?.to_stack(),
            cost_b: if read.get_bool().ok()? {
                Some(read_cost(read)?)
            } else {
                None
            },
            out_of_stock: read.get_bool().ok()?,
            uses: read.get_i32_be().ok()?,
            max_uses: read.get_i32_be().ok()?,
            xp: read.get_i32_be().ok()?,
            special_price: read.get_i32_be().ok()?,
            price_multiplier: read.get_f32_be().ok()?,
            demand: read.get_i32_be().ok()?,
        })
    }

    /// Vanilla's `MerchantOffer.getModifiedCostCount`, which clients do on their own since 1.14.
    fn price(&self) -> u8 {
        let base = i32::from(self.cost_a.item_count);
        let demand = (base.saturating_mul(self.demand) as f32 * self.price_multiplier).floor();
        let price = base
            .saturating_add((demand as i32).max(0))
            .saturating_add(self.special_price);
        price.clamp(1, i32::from(self.cost_a.get_max_stack_size())) as u8
    }

    fn write(&self, version: JavaMinecraftVersion, out: &mut Vec<u8>) -> Option<()> {
        let format = TradeFormat::of(version);
        if format >= TradeFormat::V1_20_5 {
            write_cost_for_version(&self.cost_a, version, out).ok()?;
            write_item_for_version(&self.result, version, out).ok()?;
            out.write_bool(self.cost_b.is_some()).ok()?;
            if let Some(cost) = &self.cost_b {
                write_cost_for_version(cost, version, out).ok()?;
            }
        } else {
            let mut cost_a = self.cost_a.clone();
            if format < TradeFormat::V1_14 {
                cost_a.item_count = self.price();
            }
            write_item_for_version(&cost_a, version, out).ok()?;
            write_item_for_version(&self.result, version, out).ok()?;
            if format < TradeFormat::V1_19 {
                out.write_bool(self.cost_b.is_some()).ok()?;
            }
            if self.cost_b.is_some() || format >= TradeFormat::V1_19 {
                let cost = self.cost_b.as_ref().unwrap_or(ItemStack::EMPTY);
                write_item_for_version(cost, version, out).ok()?;
            }
        }
        out.write_bool(self.out_of_stock).ok()?;
        if format >= TradeFormat::V1_8 {
            out.write_i32_be(self.uses).ok()?;
            out.write_i32_be(self.max_uses).ok()?;
        }
        if format >= TradeFormat::V1_14 {
            out.write_i32_be(self.xp).ok()?;
            out.write_i32_be(self.special_price).ok()?;
            out.write_f32_be(self.price_multiplier).ok()?;
        }
        if format >= TradeFormat::V1_14_4 {
            out.write_i32_be(self.demand).ok()?;
        }
        Some(())
    }
}

/// Skips what a 26.4 trade costs.
#[must_use]
pub fn skip_item_cost(read: &mut &[u8]) -> Option<()> {
    read_cost(read).map(|_| ())
}

/// An `ItemCost`: id, count and the components it needs.
fn read_cost(read: &mut &[u8]) -> Option<ItemStack> {
    let item = Item::from_id(u16::try_from(read.get_var_int().ok()?.0).ok()?)?;
    let count = u8::try_from(read.get_var_int().ok()?.0).ok()?;
    let mut stack = ItemStack::new(count, item);
    stack.patch = read_exact_components(read)?;
    Some(stack)
}

pub fn merchant_offers_from_current(
    mut payload: &[u8],
    version: JavaMinecraftVersion,
) -> Option<(i32, Vec<u8>)> {
    let format = TradeFormat::of(version);
    let container_id = payload.get_var_int().ok()?;
    let count = payload.get_var_int().ok()?.0;
    let trades = (0..count)
        .map(|_| Trade::read(&mut payload))
        .collect::<Option<Vec<_>>>()?;

    let mut out = Vec::new();
    if format >= TradeFormat::V1_14 {
        out.write_var_int(&container_id).ok()?;
    } else {
        out.write_i32_be(container_id.0).ok()?;
    }
    if format >= TradeFormat::V1_19 {
        out.write_var_int(&VarInt(count)).ok()?;
    } else {
        out.write_u8(u8::try_from(count).ok()?).ok()?;
    }
    for trade in &trades {
        trade.write(version, &mut out)?;
    }
    if format >= TradeFormat::V1_14 {
        // Level and experience, whether to show them and whether the villager restocks
        out.write_var_int(&payload.get_var_int().ok()?).ok()?;
        out.write_var_int(&payload.get_var_int().ok()?).ok()?;
        out.write_bool(payload.get_bool().ok()?).ok()?;
        if format >= TradeFormat::V1_14_3 {
            out.write_bool(payload.get_bool().ok()?).ok()?;
        }
        return Some((play::MERCHANT_OFFERS.to_id(version), out));
    }

    let mut message = Vec::with_capacity(out.len() + 32);
    let channel = if format == TradeFormat::V1_13 {
        "minecraft:trader_list"
    } else {
        "MC|TrList"
    };
    message.write_string(channel).ok()?;
    if format == TradeFormat::V1_7 {
        message.write_u16_be(u16::try_from(out.len()).ok()?).ok()?;
    }
    message.extend_from_slice(&out);
    Some((play::CUSTOM_PAYLOAD.to_id(version), message))
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_protocol::{
        ClientPacket,
        java::client::play::{CMerchantOffers, MerchantOffer},
    };

    use super::*;
    use crate::remap::item_id_remap::remap_item_id_for_version;

    fn offers() -> Vec<u8> {
        let stack = |item, count| ItemStackSerializer(Cow::Owned(ItemStack::new(count, item)));
        let offer = MerchantOffer {
            base_cost_a: stack(&Item::EMERALD, 10),
            output: stack(&Item::APPLE, 3),
            cost_b: None,
            reward_exp: true,
            uses: 1,
            max_uses: 16,
            xp: 5,
            special_price: -2,
            price_multiplier: 0.5,
            demand: 1,
        };
        let mut out = Vec::new();
        CMerchantOffers::new(VarInt(4), vec![offer], VarInt(2), VarInt(30), true, true)
            .write_packet_data(&mut out, &CURRENT_MC_VERSION)
            .unwrap();
        out
    }

    #[test]
    fn trades_keep_their_layout_since_1_21_5() {
        let version = JavaMinecraftVersion::V_1_20_5;
        let (id, payload) = merchant_offers_from_current(&offers(), version).unwrap();
        assert_eq!(id, play::MERCHANT_OFFERS.to_id(version));
        assert_eq!(payload.len(), offers().len());
    }

    #[test]
    fn trades_are_items_before_1_20_5() {
        let version = JavaMinecraftVersion::V_1_16_4;
        let (_, payload) = merchant_offers_from_current(&offers(), version).unwrap();
        let item = |item: &Item, count| {
            let mut out = vec![1];
            out.write_var_int(&VarInt::from(remap_item_id_for_version(item.id, version)))
                .unwrap();
            out.extend([count, 0]);
            out
        };
        let expected = [
            &[4, 1][..],
            &item(&Item::EMERALD, 10),
            &item(&Item::APPLE, 3),
            // No second item, in stock, uses, experience
            &[0, 0, 0, 0, 0, 1, 0, 0, 0, 16, 0, 0, 0, 5],
            &(-2i32).to_be_bytes(),
            &0.5f32.to_be_bytes(),
            // Demand, level, experience and both flags
            &[0, 0, 0, 1, 2, 30, 1, 1],
        ]
        .concat();
        assert_eq!(payload, expected);
    }

    #[test]
    fn trades_are_a_message_before_1_14() {
        let version = JavaMinecraftVersion::V_1_12_2;
        let (id, payload) = merchant_offers_from_current(&offers(), version).unwrap();
        assert_eq!(id, play::CUSTOM_PAYLOAD.to_id(version));
        // 10 emeralds, 5 more for the demand and 2 less for the discount
        let emeralds = [388u16.to_be_bytes(), [13, 0]].concat();
        let apples = [260u16.to_be_bytes(), [3, 0]].concat();
        let expected = [
            &b"\x09MC|TrList\0\0\0\x04\x01"[..],
            &emeralds,
            &[0, 0],
            &apples,
            &[0, 0],
            &[0, 0, 0, 0, 0, 1, 0, 0, 0, 16],
        ]
        .concat();
        assert_eq!(payload, expected);
    }
}
