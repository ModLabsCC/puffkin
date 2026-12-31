//! Changes the items in packets for a Java client to how plugins want them to look.

use bytes::Bytes;
use puffkin_data::{
    custom_item::change_items_in_text,
    item_stack::ItemStack,
    packet::{CURRENT_MC_VERSION, PacketId, clientbound::play},
};
use puffkin_protocol::{ServerPacket, java::client::play::CMerchantOffers, ser::NetworkReadExt};
use puffkin_util::text::TextComponent;

use super::packet_copy::{Author, Change, PacketCopy};
use crate::net::item_looks::{ItemLooks, Kind, Recipes, Unknown};

/// Every text with an item has the name of this hover event.
const SHOW_ITEM: &[u8] = b"show_item";

fn has_items(id: PacketId, packet: &[u8]) -> bool {
    match id {
        play::CONTAINER_SET_CONTENT
        | play::CONTAINER_SET_SLOT
        | play::SET_PLAYER_INVENTORY
        | play::SET_CURSOR_ITEM
        | play::MERCHANT_OFFERS
        | play::RECIPE_BOOK_ADD
        | play::UPDATE_RECIPES => true,
        play::SYSTEM_CHAT | play::DISGUISED_CHAT | play::PLAYER_CHAT => is_in(packet),
        _ => false,
    }
}

fn is_in(text: &[u8]) -> bool {
    text.windows(SHOW_ITEM.len()).any(|part| part == SHOW_ITEM)
}

/// Whether a packet has items that plugins can change.
pub(super) fn is_needed(packet: &[u8]) -> bool {
    let id = { packet }.get_var_int();
    id.is_ok_and(|id| has_items(PacketId(id.0), packet))
}

/// Recipes stay as they are until the player sees them.
fn has_looks(looks: &ItemLooks, id: PacketId) -> bool {
    match id {
        play::RECIPE_BOOK_ADD => looks.sees_recipes(Recipes::Book),
        play::UPDATE_RECIPES => looks.sees_recipes(Recipes::Stonecutter),
        _ => true,
    }
}

/// Adds the items in a packet that plugins have to be asked for.
pub(super) fn find_unknown(looks: &ItemLooks, packet: &[u8], unknown: &mut Vec<(Kind, ItemStack)>) {
    let mut read = packet;
    if read
        .get_var_int()
        .is_ok_and(|id| id.0 == play::MERCHANT_OFFERS.0)
        && let Ok(trade) = CMerchantOffers::read(&mut read, &CURRENT_MC_VERSION)
    {
        looks.set_trade(trade);
    }
    let mut find = Find { looks, unknown };
    let _ = PacketCopy::new(packet, &mut find).packet();
}

/// The packet with the items as they look to the player. None if they all stay as they are.
pub(super) fn dress(looks: &ItemLooks, packet: &[u8]) -> Option<Bytes> {
    let mut dress = Dress(looks);
    let mut copy = PacketCopy::new(packet, &mut dress);
    copy.packet()?;
    copy.changed.then(|| copy.written.into())
}

fn is_button(looks: &ItemLooks, slot: Option<(i32, i32)>) -> bool {
    slot.is_some_and(|(window, slot)| looks.is_button(window, slot))
}

struct Find<'a> {
    looks: &'a ItemLooks,
    unknown: &'a mut Unknown,
}

impl Change for Find<'_> {
    fn is_in_packet(&self, id: PacketId, _packet: &[u8]) -> bool {
        has_looks(self.looks, id)
    }

    fn is_in_text(&self, text: &[u8]) -> bool {
        is_in(text)
    }

    fn text(&mut self, text: &mut TextComponent, _author: Author) -> bool {
        change_items_in_text(text, &mut |stack| {
            self.looks.want(stack, false, self.unknown);
            false
        });
        false
    }

    fn item(
        &mut self,
        stack: ItemStack,
        bytes: &[u8],
        slot: Option<(i32, i32)>,
        _written: &mut Vec<u8>,
    ) -> bool {
        if let Some(kind) = Kind::read(bytes, is_button(self.looks, slot)) {
            let stack = || stack.from_client();
            self.looks.want_kind(kind, stack, self.unknown);
        }
        false
    }
}

struct Dress<'a>(&'a ItemLooks);

impl Change for Dress<'_> {
    fn is_in_packet(&self, id: PacketId, _packet: &[u8]) -> bool {
        has_looks(self.0, id)
    }

    fn is_in_text(&self, text: &[u8]) -> bool {
        is_in(text)
    }

    fn text(&mut self, text: &mut TextComponent, _author: Author) -> bool {
        change_items_in_text(text, &mut |stack| {
            let dressed = Kind::of(stack, false).and_then(|kind| self.0.dressed(&kind));
            let is_changed = dressed.is_some();
            if let Some(dressed) = dressed {
                *stack = dressed.stack.copy_with_count(stack.item_count);
            }
            is_changed
        })
    }

    fn item(
        &mut self,
        _stack: ItemStack,
        bytes: &[u8],
        slot: Option<(i32, i32)>,
        written: &mut Vec<u8>,
    ) -> bool {
        Kind::read(bytes, is_button(self.0, slot))
            .and_then(|kind| self.0.dressed(&kind))
            .is_some_and(|dressed| dressed.write_like(bytes, written).is_some())
    }
}
