//! What plugins declare: the screen, the slots and the recipes of their containers.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use arc_swap::ArcSwapOption;
use puffkin_data::data_component_impl::CookingFuelImpl;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::screen::WindowType;
use puffkin_inventory::slot_rules::{Faces, SlotAccess, SlotRule, is_listed};
use puffkin_protocol::codec::recipe::OwnedRecipeIngredient;
use puffkin_util::text::TextComponent;
use rustc_hash::FxHashMap;

use super::event::ContainerListener;
use super::recipe::ContainerRecipe;

/// The largest stack there is.
pub const MAX_COUNT: u8 = 99;

/// What the recipes of a container do with a slot, and what players may do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotRole {
    /// Recipes leave it alone.
    Storage,
    Input,
    Fuel,
    /// Players can only take from it.
    Output,
}

#[derive(Clone, Debug)]
pub struct SlotKind {
    pub role: SlotRole,
    /// Names of items, and of tags with a `#`. `None` for every item, or for every fuel.
    pub accepts: Option<Arc<[String]>>,
    pub max_count: u8,
    /// Where hoppers put items in.
    pub insert: Faces,
    /// Where hoppers take items out.
    pub extract: Faces,
}

impl SlotKind {
    fn rule(&self) -> SlotRule {
        let access = |faces, items| SlotAccess { faces, items };
        SlotRule {
            insert: access(self.insert, self.accepts.clone()),
            extract: access(self.extract, None),
        }
    }
}

/// How many slots of its own a screen has, if a container can use it.
///
/// The client fills the result of the other ones itself, or lets the player do something there
/// that is not about slots.
#[must_use]
pub const fn slots_of(screen: WindowType) -> Option<usize> {
    Some(match screen {
        WindowType::Furnace | WindowType::BlastFurnace | WindowType::Smoker => 3,
        WindowType::BrewingStand | WindowType::Hopper => 5,
        WindowType::Generic9x1 | WindowType::Generic3x3 => 9,
        WindowType::Crafting => 10,
        WindowType::Generic9x2 => 18,
        WindowType::Generic9x3 | WindowType::ShulkerBox => 27,
        WindowType::Generic9x4 => 36,
        WindowType::Generic9x5 => 45,
        WindowType::Generic9x6 => 54,
        _ => return None,
    })
}

pub struct ContainerKind {
    /// With the namespace of the plugin, like `example:crucible`.
    pub name: String,
    pub title: TextComponent,
    pub screen: WindowType,
    /// Nobody can use the slots without one.
    slots: Box<[Option<SlotKind>]>,
    rules: Box<[SlotRule]>,
    /// The first one whose inputs are there counts.
    pub recipes: Vec<ContainerRecipe>,
    /// What burns, and for how many ticks. Empty for everything that burns in a furnace.
    pub fuels: Vec<(OwnedRecipeIngredient, u32)>,
    pub listener: Option<ContainerListener>,
}

impl ContainerKind {
    /// # Errors
    /// A container like this can't work.
    pub fn new(
        name: String,
        title: TextComponent,
        screen: WindowType,
        slots: Vec<(usize, SlotKind)>,
    ) -> Result<Self, String> {
        if !is_full_name(&name) {
            return Err(format!(
                "\"{name}\" is not a name like \"example:crucible\""
            ));
        }
        let count =
            slots_of(screen).ok_or_else(|| "a container can't have this screen".to_owned())?;
        let mut kinds = vec![None; count].into_boxed_slice();
        for (index, slot) in slots {
            let place = kinds.get_mut(index).ok_or_else(|| {
                format!("the screen has {count} slots, so there is no slot {index}")
            })?;
            if place.is_some() {
                return Err(format!("slot {index} is declared twice"));
            }
            if !(1..=MAX_COUNT).contains(&slot.max_count) {
                return Err(format!("slot {index} has to hold 1 to {MAX_COUNT} items"));
            }
            *place = Some(slot);
        }
        let rules = kinds
            .iter()
            .map(|slot| slot.as_ref().map_or_else(closed, SlotKind::rule))
            .collect();
        Ok(Self {
            name,
            title,
            screen,
            slots: kinds,
            rules,
            recipes: Vec::new(),
            fuels: Vec::new(),
            listener: None,
        })
    }

    /// # Errors
    /// The slots can't hold what the recipe needs or makes.
    pub fn add_recipe(&mut self, recipe: ContainerRecipe) -> Result<(), String> {
        recipe
            .check(self)
            .map_err(|error| format!("recipe \"{}\": {error}", recipe.id))?;
        if self.recipes.iter().any(|other| other.id == recipe.id) {
            return Err(format!("there are two recipes \"{}\"", recipe.id));
        }
        self.recipes.push(recipe);
        Ok(())
    }

    #[must_use]
    pub const fn slot_count(&self) -> usize {
        self.slots.len()
    }

    #[must_use]
    pub fn slot(&self, index: usize) -> Option<&SlotKind> {
        self.slots.get(index)?.as_ref()
    }

    /// The numbers of the slots with this role.
    pub fn slots_with(&self, role: SlotRole) -> impl Iterator<Item = usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(move |(index, slot)| {
                slot.as_ref()
                    .is_some_and(|slot| slot.role == role)
                    .then_some(index)
            })
    }

    /// What hoppers may do with a slot.
    #[must_use]
    pub fn rule(&self, slot: usize) -> SlotRule {
        self.rules.get(slot).cloned().unwrap_or_else(closed)
    }

    /// Whether players and hoppers can put the item into the slot, if it has room.
    #[must_use]
    pub fn takes(&self, slot: usize, stack: &ItemStack) -> bool {
        let Some(slot) = self.slot(slot) else {
            return false;
        };
        match (&slot.accepts, slot.role) {
            (_, SlotRole::Output) => false,
            (Some(names), _) => is_listed(stack.get_item(), names),
            (None, SlotRole::Fuel) => self.burn_time(stack).is_some(),
            (None, _) => true,
        }
    }

    /// How long one item of the stack burns.
    #[must_use]
    pub fn burn_time(&self, stack: &ItemStack) -> Option<u32> {
        if self.fuels.is_empty() {
            let fuel = stack.get_data_component::<CookingFuelImpl>()?;
            return Some(fuel.get_burn_ticks(false).into()).filter(|ticks| *ticks > 0);
        }
        self.fuels
            .iter()
            .find(|(fuel, _)| fuel.matches_except_count(stack))
            .map(|(_, ticks)| *ticks)
    }
}

/// What hoppers may do with a slot that nobody can use.
pub(super) const fn closed() -> SlotRule {
    const CLOSED: SlotAccess = SlotAccess {
        faces: Faces::NONE,
        items: None,
    };
    SlotRule {
        insert: CLOSED,
        extract: CLOSED,
    }
}

fn is_full_name(name: &str) -> bool {
    let is_part = |part: &str, extra: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || extra.contains(c))
    };
    name.split_once(':')
        .is_some_and(|(space, path)| is_part(space, "_-.") && is_part(path, "_-./"))
}

/// A name for containers. It stays when the plugin goes, so that its containers find the kind
/// again when the plugin comes back.
pub struct KindName {
    pub name: Box<str>,
    kind: ArcSwapOption<ContainerKind>,
    /// Goes up when the kind comes or goes.
    changes: AtomicU32,
}

impl KindName {
    /// The kind, while its plugin runs.
    #[must_use]
    pub fn kind(&self) -> Option<Arc<ContainerKind>> {
        self.kind.load_full()
    }

    #[must_use]
    pub fn change_count(&self) -> u32 {
        self.changes.load(Ordering::Acquire)
    }

    fn set(&self, kind: Option<Arc<ContainerKind>>) {
        self.kind.store(kind);
        self.changes.fetch_add(1, Ordering::Release);
    }
}

struct Registered {
    name: Arc<KindName>,
    plugin: Option<String>,
}

/// The kinds of containers on a server.
#[derive(Default)]
pub struct ContainerKinds {
    kinds: RwLock<FxHashMap<Box<str>, Registered>>,
    is_used: AtomicBool,
}

impl ContainerKinds {
    /// Whether there was a kind since the server started. While there is none, blocks aren't asked
    /// for a container of a plugin.
    #[must_use]
    pub fn are_used(&self) -> bool {
        self.is_used.load(Ordering::Relaxed)
    }

    /// Declares a kind for a plugin, or replaces the one it has declared before.
    ///
    /// # Errors
    /// Another plugin has a kind with this name.
    pub fn register(&self, plugin: &str, kind: ContainerKind) -> Result<(), String> {
        let mut kinds = self.kinds.write().unwrap_or_else(PoisonError::into_inner);
        let registered = kinds
            .entry(kind.name.as_str().into())
            .or_insert_with(|| Registered::new(&kind.name));
        if let Some(owner) = &registered.plugin
            && owner != plugin
        {
            return Err(format!("\"{}\" belongs to the plugin {owner}", kind.name));
        }
        registered.plugin = Some(plugin.to_owned());
        registered.name.set(Some(Arc::new(kind)));
        self.is_used.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Takes back the kinds of a plugin for which `is_meant` holds, and returns whether there were
    /// any. Their containers stay saved, but nobody can use them.
    pub fn unregister(&self, plugin: &str, is_meant: impl Fn(&str) -> bool) -> bool {
        let mut kinds = self.kinds.write().unwrap_or_else(PoisonError::into_inner);
        let mut is_any = false;
        for registered in kinds.values_mut() {
            if registered.plugin.as_deref() == Some(plugin) && is_meant(&registered.name.name) {
                registered.plugin = None;
                registered.name.set(None);
                is_any = true;
            }
        }
        is_any
    }

    /// The kind of this name.
    ///
    /// # Errors
    /// Its plugin doesn't run.
    pub(super) fn find_running(&self, name: &str) -> Result<Arc<KindName>, String> {
        let kind = self.find(name);
        if kind.kind().is_none() {
            return Err(format!("there is no kind of container \"{name}\""));
        }
        Ok(kind)
    }

    /// The kind of this name, whether or not its plugin runs.
    #[must_use]
    pub fn find(&self, name: &str) -> Arc<KindName> {
        let known = self
            .kinds
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)
            .map(|registered| registered.name.clone());
        known.unwrap_or_else(|| {
            self.kinds
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(name.into())
                .or_insert_with(|| Registered::new(name))
                .name
                .clone()
        })
    }
}

impl Registered {
    fn new(name: &str) -> Self {
        Self {
            name: Arc::new(KindName {
                name: name.into(),
                kind: ArcSwapOption::empty(),
                changes: AtomicU32::new(0),
            }),
            plugin: None,
        }
    }
}
