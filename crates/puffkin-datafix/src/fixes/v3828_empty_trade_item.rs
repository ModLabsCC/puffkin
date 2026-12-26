//! Vanilla `EmptyItemInVillagerTradeFix` (data version 3828).

use puffkin_nbt::compound::NbtCompound;

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{Node, walk},
};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::VillagerTrade(trade) = node
            && trade.get_compound("buyB").is_none_or(is_empty_stack)
        {
            trade.child_tags.remove("buyB");
        }
    });
}

pub fn is_empty_stack(stack: &NbtCompound) -> bool {
    stack
        .get_string("id")
        .is_none_or(|id| ensure_namespaced(id) == "minecraft:air")
        || stack.get_numeric_int("count").unwrap_or(0) == 0
}
