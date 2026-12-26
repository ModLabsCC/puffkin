//! Block entities, entities and items in the layout of clients with an older version, and back.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    CURRENT_DATA_VERSION, DataFixType, FixContext,
    fixes::{
        FIXES,
        util::{compound_mut, visit_item_stacks},
    },
    update_to_current,
};

/// Lowest data version clients can have (Minecraft 1.20).
pub const MINIMUM_CLIENT_DATA_VERSION: i32 = 3463;

const CUSTOM_DATA: &str = "minecraft:custom_data";

/// Holds the components that the old layout has no place for. Vanilla ignores it, and clients send
/// it back when they copy the item.
const LOST_COMPONENTS: &str = "puffkin:components";

/// Rewrites current data to how a client with the data version stores it.
pub fn to_client(fix_type: DataFixType, nbt: &mut NbtCompound, version: i32) {
    if version >= CURRENT_DATA_VERSION {
        return;
    }
    keep_lost_components(fix_type, nbt, version);
    revert(fix_type, nbt, version);
}

/// Upgrades data from a client, which may have got it from [`to_client`].
pub fn from_client(fix_type: DataFixType, nbt: &mut NbtCompound, version: i32) {
    if !update_to_current(fix_type, nbt, version, &FixContext::default()) {
        return;
    }
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        let Some(components) = compound_mut(stack, "components") else {
            return;
        };
        let Some(custom_data) = compound_mut(components, CUSTOM_DATA) else {
            return;
        };
        if let Some(lost) = custom_data.child_tags.remove(LOST_COMPONENTS) {
            if custom_data.is_empty() {
                components.child_tags.remove(CUSTOM_DATA);
            }
            if let NbtTag::Compound(lost) = lost {
                components.child_tags.extend(lost.child_tags);
            }
        }
    });
}

fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, version: i32) {
    let newer = FIXES.iter().rev().take_while(|fix| fix.version > version);
    for revert in newer.filter_map(|fix| fix.revert) {
        revert(fix_type, nbt, &FixContext::default());
    }
}

/// Puts the components that would not come back from the client into the item's custom data.
fn keep_lost_components(fix_type: DataFixType, nbt: &mut NbtCompound, version: i32) {
    let mut has_components = false;
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        has_components |= stack.has("components");
    });
    if !has_components {
        return;
    }

    let mut returned = nbt.clone();
    revert(fix_type, &mut returned, version);
    update_to_current(fix_type, &mut returned, version, &FixContext::default());
    let mut stacks = Vec::new();
    visit_item_stacks(fix_type, &mut returned, &mut |stack| {
        stacks.push(stack.child_tags.remove("components"));
    });

    let mut stacks = stacks.into_iter();
    visit_item_stacks(fix_type, nbt, &mut |stack| {
        let returned = match stacks.next() {
            Some(Some(NbtTag::Compound(components))) => components,
            _ => NbtCompound::new(),
        };
        let Some(components) = compound_mut(stack, "components") else {
            return;
        };
        let lost: NbtCompound = components
            .child_tags
            .iter()
            .filter(|(key, value)| returned.get(key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !lost.is_empty() {
            let mut custom_data = components
                .get_compound(CUSTOM_DATA)
                .cloned()
                .unwrap_or_default();
            custom_data.put_compound(LOST_COMPONENTS, lost);
            components.put_compound(CUSTOM_DATA, custom_data);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_without_a_place_come_back() {
        let mut components = NbtCompound::new();
        components.put_int("minecraft:max_stack_size", 1);
        components.put_int("minecraft:damage", 3);
        let mut stack = NbtCompound::new();
        stack.put_string("id", "minecraft:stick".to_string());
        stack.put_int("count", 1);
        stack.put_compound("components", components);

        let mut old = stack.clone();
        to_client(
            DataFixType::ItemStack,
            &mut old,
            MINIMUM_CLIENT_DATA_VERSION,
        );
        let tag = old.get_compound("tag").unwrap();
        assert_eq!(tag.get_int("Damage"), Some(3));
        let lost = tag.get_compound(LOST_COMPONENTS).unwrap();
        assert_eq!(lost.child_tags.len(), 1);

        from_client(
            DataFixType::ItemStack,
            &mut old,
            MINIMUM_CLIENT_DATA_VERSION,
        );
        assert_eq!(old, stack);
    }
}
