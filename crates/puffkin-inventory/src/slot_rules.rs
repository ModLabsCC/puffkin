//! What a plugin decided about the slots of a container.
//!
//! Hoppers, droppers and crafters ask here before they ask the container. Without a rule for a
//! slot, the container decides as usual.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use puffkin_data::BlockDirection;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::Taggable;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;

const RULES: &str = "puffkin:slot_rules";
const SLOT: &str = "Slot";
const INSERT: &str = "insert";
const EXTRACT: &str = "extract";
const FACES: &str = "faces";
const ITEMS: &str = "items";

/// Some of the six faces of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Faces(u8);

impl Faces {
    pub const NONE: Self = Self(0);

    #[must_use]
    pub const fn with(self, face: BlockDirection) -> Self {
        Self(self.0 | 1 << face as u8)
    }

    #[must_use]
    pub const fn contains(self, face: BlockDirection) -> bool {
        self.0 & 1 << face as u8 != 0
    }
}

/// Through which faces a slot can be reached, and with which items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotAccess {
    pub faces: Faces,
    /// Names of items, and of tags with a `#`. `None` for every item.
    pub items: Option<Arc<[String]>>,
}

impl SlotAccess {
    #[must_use]
    pub fn allows(&self, stack: &ItemStack, face: BlockDirection) -> bool {
        self.faces.contains(face)
            && self
                .items
                .as_ref()
                .is_none_or(|names| is_listed(stack.get_item(), names))
    }

    fn from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            faces: Faces(nbt.get_byte(FACES).unwrap_or(0) as u8),
            items: nbt.get_list(ITEMS).map(|names| {
                names
                    .iter()
                    .filter_map(NbtTag::extract_string)
                    .map(ToString::to_string)
                    .collect()
            }),
        }
    }

    fn to_nbt(&self) -> NbtCompound {
        let mut nbt = NbtCompound::new();
        nbt.put_byte(FACES, self.faces.0 as i8);
        if let Some(items) = &self.items {
            let names = items
                .iter()
                .map(|name| NbtTag::String(name.as_str().into()));
            nbt.put_list(ITEMS, names.collect());
        }
        nbt
    }
}

/// Whether one of the `names` is the one of the item, or with a `#` the one of a tag it has.
#[must_use]
pub fn is_listed(item: &Item, names: &[String]) -> bool {
    names.iter().any(|name| {
        name.strip_prefix('#').map_or_else(
            || name.strip_prefix("minecraft:").unwrap_or(name) == item.registry_key,
            |tag| item.is_tagged_with(tag) == Some(true),
        )
    })
}

/// What comes into a slot and what goes out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotRule {
    pub insert: SlotAccess,
    pub extract: SlotAccess,
}

/// The rules for the slots of one container. They are saved with it.
///
/// Every container has this, and hardly any has a rule. So it only takes up memory once there is
/// one, and until then it is a single read for a hopper to find out.
#[derive(Default)]
pub struct SlotRules(OnceLock<Box<RwLock<BTreeMap<usize, SlotRule>>>>);

impl SlotRules {
    #[must_use]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }

    #[must_use]
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let rules = Self::new();
        for entry in nbt.get_list(RULES).unwrap_or_default() {
            if let Some(entry) = entry.extract_compound()
                && let Some(slot) = entry.get_byte(SLOT)
                && let Some(insert) = entry.get_compound(INSERT)
                && let Some(extract) = entry.get_compound(EXTRACT)
            {
                let rule = SlotRule {
                    insert: SlotAccess::from_nbt(insert),
                    extract: SlotAccess::from_nbt(extract),
                };
                rules.set(usize::from(slot as u8), Some(rule));
            }
        }
        rules
    }

    pub fn write_nbt(&self, nbt: &mut NbtCompound) {
        let Some(rules) = self.0.get() else {
            return;
        };
        let rules = rules.read().unwrap_or_else(PoisonError::into_inner);
        if rules.is_empty() {
            return;
        }
        let entries = rules.iter().map(|(slot, rule)| {
            let mut entry = NbtCompound::new();
            entry.put_byte(SLOT, *slot as i8);
            entry.put_compound(INSERT, rule.insert.to_nbt());
            entry.put_compound(EXTRACT, rule.extract.to_nbt());
            NbtTag::Compound(entry)
        });
        nbt.put_list(RULES, entries.collect());
    }

    /// Whether no slot ever had a rule.
    #[must_use]
    pub fn are_unused(&self) -> bool {
        self.0.get().is_none()
    }

    #[must_use]
    pub fn get(&self, slot: usize) -> Option<SlotRule> {
        self.0
            .get()?
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&slot)
            .cloned()
    }

    /// Whether the slot has a rule against `stack` leaving through `face`.
    #[must_use]
    pub fn hold_back(&self, slot: usize, stack: &ItemStack, face: BlockDirection) -> bool {
        self.get(slot)
            .is_some_and(|rule| !rule.extract.allows(stack, face))
    }

    /// The caller marks the container as unsaved afterwards. Hoppers that wait then try again too.
    pub fn set(&self, slot: usize, rule: Option<SlotRule>) {
        if rule.is_none() && self.are_unused() {
            return;
        }
        let mut rules = self
            .0
            .get_or_init(Box::default)
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        match rule {
            Some(rule) => rules.insert(slot, rule),
            None => rules.remove(&slot),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_only_let_through_what_they_name() {
        let access = |items: Option<&[&str]>| SlotAccess {
            faces: Faces::NONE
                .with(BlockDirection::Down)
                .with(BlockDirection::East),
            items: items.map(|items| items.iter().map(ToString::to_string).collect()),
        };
        let coal = ItemStack::new(1, &Item::COAL);
        for (items, is_allowed) in [
            (None, true),
            (Some(&["minecraft:coal"][..]), true),
            (Some(&["dirt", "coal"]), true),
            (Some(&["#minecraft:coals"]), true),
            (Some(&["minecraft:charcoal", "#minecraft:logs"]), false),
            (Some(&["#minecraft:no_such_tag"]), false),
            (Some(&[]), false),
        ] {
            let access = access(items);
            assert_eq!(access.allows(&coal, BlockDirection::East), is_allowed);
            assert!(!access.allows(&coal, BlockDirection::Up));
        }
    }

    #[test]
    fn only_containers_with_rules_save_any() {
        let rules = SlotRules::default();
        let saved = |rules: &SlotRules| {
            let mut nbt = NbtCompound::new();
            rules.write_nbt(&mut nbt);
            nbt
        };
        rules.set(3, None);
        assert!(rules.are_unused());
        assert!(saved(&rules).is_empty());

        let rule = SlotRule {
            insert: SlotAccess {
                faces: Faces::NONE
                    .with(BlockDirection::Up)
                    .with(BlockDirection::West),
                items: Some(["#minecraft:logs".to_owned()].into()),
            },
            extract: SlotAccess {
                faces: Faces::NONE,
                items: None,
            },
        };
        rules.set(26, Some(rule.clone()));
        let loaded = SlotRules::from_nbt(&saved(&rules));
        assert_eq!(loaded.get(26), Some(rule));
        assert_eq!(loaded.get(0), None);

        rules.set(26, None);
        assert!(saved(&rules).is_empty());
    }
}
