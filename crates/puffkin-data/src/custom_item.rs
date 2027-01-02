//! Items that data packs add.
//!
//! Java clients only know the vanilla items. They get the base of a custom item with the
//! components that differ from it, and the name of the item in its custom data, which creative
//! clients send back.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::text::TextComponent;
use puffkin_util::text::click::DIALOG_FOR_CLIENTS;
use puffkin_util::text::hover::{ITEM_FOR_CLIENTS, ItemComponents};

use crate::custom_block::show_blocks;
use crate::data_component::DataComponent;
use crate::data_component_impl::{
    BundleContentsImpl, ChargedProjectilesImpl, ContainerImpl, CustomDataImpl, CustomNameImpl,
    DataComponentImpl, ItemModelImpl, ItemNameImpl, LoreImpl, MaxDamageImpl, MaxStackSizeImpl,
    PotDecorationsImpl, SulfurCubeContentImpl, UseCooldownImpl, UseRemainderImpl,
    WrittenBookContentImpl, get, get_mut, read_data,
};
use crate::item::Item;
use crate::item_stack::ItemStack;
use crate::item_text::{self, ItemTextStyle};

/// The components of a stack that differ from its item. None for a removed one.
pub type ComponentPatch = Vec<(DataComponent, Option<Box<dyn DataComponentImpl>>)>;

/// What sets a custom item apart from the vanilla ones.
pub struct CustomItem {
    /// The vanilla item it works like and that clients show.
    pub base: &'static Item,
    /// The components that differ from those of the base.
    patch: ComponentPatch,
    /// The PNG for Bedrock clients, which don't get the resource pack of Java.
    pub picture: Option<Box<[u8]>>,
}

/// The custom data that tells which custom item a client holds.
const CLIENT_MARKER: &str = "puffkin:custom_item";

/// The custom data in which the client mod Jade looks for the name of an item that only the
/// server knows. It shows the namespace below the item.
const JADE_MARKER: &str = "$jade:stack";

/// The custom data that keeps the components in which clients see the names of other items, or
/// another text.
const CLIENT_NAMES: &str = "puffkin:components";
/// Comes before the name of a component there that the stack only has for clients.
const ADDED: char = '+';
/// Comes before the name of a component there that the stack doesn't have, but its item does.
const REMOVED: char = '!';

/// The item that stands for one nothing defines (any more). Its custom data keeps that one under
/// the same name, so that players get it back.
const MISSING: &str = "puffkin:missing_item";
pub const MISSING_ID: u16 = Item::BUILT_IN_COUNT;

#[derive(Default)]
struct Items {
    by_id: Vec<&'static Item>,
    by_name: HashMap<&'static str, &'static Item>,
}

impl Items {
    fn add(
        &mut self,
        name: &str,
        base: &'static Item,
        mut patch: ComponentPatch,
        picture: Option<Box<[u8]>>,
    ) -> Result<&'static Item, String> {
        settle(name, base, &mut patch);
        if let Some(item) = self.by_name.get(name).copied() {
            let same = item.custom.is_some_and(|old| {
                old.base == base && equal(&old.patch, &patch) && old.picture == picture
            });
            let changed = "it changed, which takes a restart of the server";
            return same.then_some(item).ok_or_else(|| changed.to_owned());
        }
        let id = usize::from(Item::BUILT_IN_COUNT) + self.by_id.len();
        let id = u16::try_from(id).map_err(|_| "there are too many items")?;
        let name: &'static str = Box::leak(name.into());
        let item: &'static Item = Box::leak(Box::new(define(id, name, base, patch, picture)?));
        self.by_id.push(item);
        self.by_name.insert(name, item);
        Ok(item)
    }
}

static ITEMS: LazyLock<RwLock<Items>> = LazyLock::new(|| {
    let lore = "The plugin or data pack of this item is missing. It comes back with it.";
    let patch: ComponentPatch = vec![
        (
            DataComponent::ItemModel,
            Some(Box::new(ItemModelImpl {
                id: Cow::Borrowed("minecraft:barrier"),
            })),
        ),
        (
            DataComponent::Lore,
            Some(Box::new(LoreImpl {
                lines: vec![TextComponent::text(lore)],
            })),
        ),
    ];
    let mut items = Items::default();
    items.add(MISSING, &Item::PAPER, patch, None).unwrap();
    let _ = ITEM_FOR_CLIENTS.set(show_item);
    let _ = DIALOG_FOR_CLIENTS.set(show_items);
    RwLock::new(items)
});

/// The stacks in a component.
fn stacks_in(component: &mut dyn DataComponentImpl) -> Vec<&mut ItemStack> {
    match component.get_self_enum() {
        DataComponent::BundleContents => {
            let contents = get_mut::<BundleContentsImpl>(component);
            contents.items.iter_mut().collect()
        }
        DataComponent::Container => {
            let container = get_mut::<ContainerImpl>(component);
            container.items.iter_mut().map(|(_, stack)| stack).collect()
        }
        DataComponent::UseRemainder => {
            let remainder = get_mut::<UseRemainderImpl>(component);
            remainder.remainder.iter_mut().collect()
        }
        DataComponent::SulfurCubeContent => {
            vec![&mut get_mut::<SulfurCubeContentImpl>(component).item]
        }
        DataComponent::PotDecorations => {
            let pot = get_mut::<PotDecorationsImpl>(component);
            let sides = [&mut pot.back, &mut pot.left, &mut pot.right, &mut pot.front];
            sides.into_iter().flatten().collect()
        }
        _ => Vec::new(),
    }
}

/// Calls `change`, which tells if it did, for the stacks in a component.
fn change_stacks(
    component: &mut dyn DataComponentImpl,
    change: &mut dyn FnMut(&mut ItemStack) -> bool,
) -> bool {
    let mut changed = false;
    if component.get_self_enum() == DataComponent::ChargedProjectiles {
        for projectile in &mut get_mut::<ChargedProjectilesImpl>(component).projectiles {
            changed |= change_nbt(projectile, change);
        }
    }
    for stack in stacks_in(component) {
        changed |= change(stack);
    }
    changed
}

fn change_nbt(nbt: &mut NbtCompound, change: &mut dyn FnMut(&mut ItemStack) -> bool) -> bool {
    let Some(mut stack) = ItemStack::read_item_stack(nbt) else {
        return false;
    };
    if !change(&mut stack) {
        return false;
    }
    let Some(changed) = stack.to_nbt() else {
        return false;
    };
    // The slot is next to them.
    nbt.child_tags.remove("components");
    nbt.child_tags.extend(changed.child_tags);
    true
}

/// The components that name items instead of holding them.
const NAMING_ITEMS: [DataComponent; 2] = [DataComponent::Repairable, DataComponent::Lock];

/// The components that players read.
const TEXTS: [DataComponent; 4] = [
    DataComponent::CustomName,
    DataComponent::ItemName,
    DataComponent::Lore,
    DataComponent::WrittenBookContent,
];

/// The other components that a [look](crate::item_look::ItemLook) can change.
const LOOKS: [DataComponent; 2] = [DataComponent::TooltipDisplay, DataComponent::TooltipStyle];

/// The texts in a component.
fn texts_in(component: &mut dyn DataComponentImpl) -> Vec<&mut TextComponent> {
    match component.get_self_enum() {
        DataComponent::CustomName => vec![&mut get_mut::<CustomNameImpl>(component).name],
        DataComponent::ItemName => match get_mut::<ItemNameImpl>(component) {
            ItemNameImpl::Text(name) => vec![name],
            ItemNameImpl::Key(_) => Vec::new(),
        },
        DataComponent::Lore => {
            let lore = get_mut::<LoreImpl>(component);
            lore.lines.iter_mut().collect()
        }
        DataComponent::WrittenBookContent => {
            let book = get_mut::<WrittenBookContentImpl>(component);
            book.pages.iter_mut().collect()
        }
        _ => Vec::new(),
    }
}

/// Keeps how a component was, so that [`ItemStack::from_client`] can bring it back.
pub(crate) fn remember(patch: &ComponentPatch, id: DataComponent, before: &mut NbtCompound) {
    let name = id.to_name();
    match patch.iter().find(|(other, _)| *other == id) {
        Some((_, Some(value))) => before.put(name, value.write_data()),
        Some((_, None)) => before.put_compound(&format!("{REMOVED}{name}"), NbtCompound::new()),
        None => before.put_compound(&format!("{ADDED}{name}"), NbtCompound::new()),
    }
}

/// Puts what [`remember`] kept into the custom data. What was there before is even older.
fn keep(before: NbtCompound, data: &mut NbtCompound) {
    let mut before = before;
    if let Some(earlier) = data.get_compound(CLIENT_NAMES) {
        // What a component was at first is enough.
        before.child_tags.retain(|state, _| {
            let id = state.trim_start_matches([ADDED, REMOVED]);
            let mut states = earlier.child_tags.keys();
            !states.any(|earlier| earlier.trim_start_matches([ADDED, REMOVED]) == id)
        });
        before.child_tags.extend(earlier.child_tags.clone());
    }
    data.put_compound(CLIENT_NAMES, before);
}

/// Like [`keep`], for a stack.
pub(crate) fn keep_in(stack: &mut ItemStack, before: NbtCompound) {
    let mut data = stack.custom_data_compound().cloned().unwrap_or_default();
    keep(before, &mut data);
    stack.set_data_component(CustomDataImpl::new(data));
}

/// Lets components name the bases of custom items, and returns the data of those that changed.
fn show_names(patch: &mut ComponentPatch) -> NbtCompound {
    let mut before = NbtCompound::new();
    for (id, value) in patch {
        if let Some(value) = value
            && NAMING_ITEMS.contains(id)
            && let NbtTag::Compound(data) = value.write_data()
        {
            let mut shown = data.clone();
            if show_items(&mut shown)
                && let Some(shown) = read_data(*id, &NbtTag::Compound(shown))
            {
                *value = shown;
                before.put_compound(id.to_name(), data);
            }
        }
    }
    before
}

/// [`ItemStack::for_client`] for a stack and all in it.
fn show_to_client(stack: &mut ItemStack) -> bool {
    let shown = match stack.for_client() {
        Cow::Owned(shown) => Some(shown),
        Cow::Borrowed(_) => None,
    };
    let mut changed = shown.is_some();
    if let Some(shown) = shown {
        *stack = shown;
    }
    for (_, value) in &mut stack.patch {
        if let Some(value) = value {
            changed |= change_stacks(value.as_mut(), &mut show_to_client);
        }
    }
    changed
}

/// Turns the custom items in the data of a block entity into what clients know.
pub fn show_block_entity(nbt: &mut NbtCompound) {
    for (key, value) in &mut nbt.child_tags {
        match (key.as_ref(), value) {
            ("Items", NbtTag::List(items)) => {
                for item in items {
                    if let NbtTag::Compound(item) = item {
                        change_nbt(item, &mut show_to_client);
                    }
                }
            }
            ("item" | "Item" | "Book" | "RecordItem" | "display_item", NbtTag::Compound(item)) => {
                change_nbt(item, &mut show_to_client);
            }
            ("sherds", NbtTag::Compound(sides)) => {
                for (_, side) in &mut sides.child_tags {
                    if let NbtTag::Compound(side) = side {
                        change_nbt(side, &mut show_to_client);
                    }
                }
            }
            ("shared_data", NbtTag::Compound(data)) => show_block_entity(data),
            ("blockState", NbtTag::Compound(state)) => {
                show_blocks(state);
            }
            _ => {}
        }
    }
}

/// Turns the custom items that a dialog or an entry of a registry names into what clients know,
/// and tells if there were any. A client leaves over any other.
pub fn show_items(nbt: &mut NbtCompound) -> bool {
    let mut changed = false;
    for (key, value) in &mut nbt.child_tags {
        let names = matches!(&**key, "items" | "supported_items" | "primary_items");
        changed |= match value {
            NbtTag::String(name) if names => show_name(name),
            NbtTag::String(name) if &**key == "item" => {
                let mut item = NbtCompound::new();
                item.put_string("id", name.to_string());
                let custom = change_nbt(&mut item, &mut show_to_client);
                if custom {
                    *value = NbtTag::Compound(item);
                }
                custom
            }
            NbtTag::Compound(inside) => {
                (&**key == "item" && change_nbt(inside, &mut show_to_client)) || show_items(inside)
            }
            NbtTag::List(values) => values.iter_mut().fold(false, |changed, value| {
                changed
                    | match value {
                        NbtTag::String(name) if names => show_name(name),
                        NbtTag::Compound(inside) => show_items(inside),
                        _ => false,
                    }
            }),
            _ => false,
        };
    }
    changed
}

fn show_name(name: &mut Box<str>) -> bool {
    let custom = Item::from_registry_key(name).filter(|item| item.custom.is_some());
    if let Some(item) = custom {
        *name = item.base().full_name().into();
    }
    custom.is_some()
}

/// The stack that a text shows in the tooltip of the item `name`.
fn read_shown(name: &str, changes: Option<&ItemComponents>) -> Option<ItemStack> {
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", name.to_owned());
    if let Some(changes) = changes {
        nbt.put("components", changes.to_nbt());
    }
    ItemStack::read_item_stack(&nbt)
}

fn write_shown(stack: &ItemStack) -> Option<(Cow<'static, str>, ItemComponents)> {
    let nbt = stack.to_nbt()?;
    let components = ItemComponents::from_nbt(nbt.get_compound("components")?);
    Some((stack.item.full_name(), components))
}

/// What the tooltip of the item `name` shows, see [`ITEM_FOR_CLIENTS`].
fn show_item(
    name: &str,
    changes: Option<&ItemComponents>,
) -> Option<(Cow<'static, str>, ItemComponents)> {
    let mut stack = read_shown(name, changes)?;
    show_to_client(&mut stack).then(|| write_shown(&stack))?
}

/// Calls `change`, which tells if it did, for the items that a text for a client shows when
/// players point at it. They are as they were before [`ItemStack::for_client`].
pub fn change_items_in_text(
    text: &mut TextComponent,
    change: &mut dyn FnMut(&mut ItemStack) -> bool,
) -> bool {
    text.change_items(&mut |name, components| {
        let stack = read_shown(name, components.as_ref());
        let changed = stack.and_then(|stack| {
            let mut stack = stack.from_client();
            change(&mut stack).then(|| write_shown(&stack))?
        });
        let is_changed = changed.is_some();
        if let Some((item, changes)) = changed {
            *name = item;
            *components = Some(changes);
        }
        is_changed
    })
}

pub(crate) fn set(
    patch: &mut ComponentPatch,
    id: DataComponent,
    value: Option<Box<dyn DataComponentImpl>>,
) {
    match patch.iter_mut().find(|(other, _)| *other == id) {
        Some((_, old)) => *old = value,
        None => patch.push((id, value)),
    }
}

fn equal(a: &ComponentPatch, b: &ComponentPatch) -> bool {
    a.len() == b.len()
        && a.iter().all(|(id, value)| {
            let other = b.iter().find(|(other, _)| other == id);
            other.is_some_and(|(_, other)| match (value, other) {
                (Some(value), Some(other)) => value.equal(other.as_ref()),
                (value, other) => value.is_none() && other.is_none(),
            })
        })
}

/// Leaves only what differs from `base` in the `patch` of the item `name`.
fn settle(name: &str, base: &'static Item, patch: &mut ComponentPatch) {
    let of_base = |id| {
        let component = base.components.iter().find(|(other, _)| *other == id);
        component.map(|(_, value)| *value)
    };
    // Vanilla cools down by the vanilla item if there is no group.
    let cooldown = match patch
        .iter()
        .find(|(id, _)| *id == DataComponent::UseCooldown)
    {
        Some((_, cooldown)) => cooldown.as_deref(),
        None => of_base(DataComponent::UseCooldown),
    };
    if let Some(cooldown) = cooldown.map(get::<UseCooldownImpl>)
        && cooldown.cooldown_group.is_none()
    {
        let cooldown = UseCooldownImpl::new(cooldown.seconds, Some(name.to_owned()));
        set(patch, DataComponent::UseCooldown, Some(Box::new(cooldown)));
    }
    patch.retain(|(id, value)| match (value, of_base(*id)) {
        (Some(value), Some(base)) => !value.equal(base),
        (value, base) => value.is_some() || base.is_some(),
    });
}

fn define(
    id: u16,
    name: &'static str,
    base: &'static Item,
    patch: ComponentPatch,
    picture: Option<Box<[u8]>>,
) -> Result<Item, String> {
    let unchanged = base.components.iter().copied();
    let mut components: Vec<(DataComponent, &'static dyn DataComponentImpl)> = unchanged
        .filter(|(id, _)| patch.iter().all(|(other, _)| other != id))
        .collect();
    for (id, value) in &patch {
        if let Some(value) = value {
            components.push((*id, Box::leak(value.clone())));
        }
    }
    let component = |id| {
        let component = components.iter().find(|(other, _)| *other == id);
        component.map(|(_, value)| *value)
    };
    let wears_out = component(DataComponent::MaxDamage).is_some();
    let stack_size = component(DataComponent::MaxStackSize).map(get::<MaxStackSizeImpl>);
    if wears_out && stack_size.is_some_and(|value| value.size > 1) {
        return Err("an item with max_damage needs a max_stack_size of 1".to_owned());
    }
    Ok(Item {
        id,
        registry_key: name,
        crafting_remainder: base.crafting_remainder,
        components: Box::leak(components.into()),
        custom: Some(Box::leak(Box::new(CustomItem {
            base,
            patch,
            picture,
        }))),
    })
}

/// Adds the item `name`, which is `base` with other components, for as long as the server runs.
/// Adding the same one again changes nothing.
pub fn add(
    name: &str,
    base: &'static Item,
    patch: ComponentPatch,
    picture: Option<Box<[u8]>>,
) -> Result<&'static Item, String> {
    ITEMS.write().unwrap().add(name, base, patch, picture)
}

/// The items that exist so far, in the order of their ids. Others only come after them.
#[must_use]
pub fn all() -> Vec<&'static Item> {
    ITEMS.read().unwrap().by_id.clone()
}

/// Whether there are any. The one that stands for a missing one doesn't count.
#[must_use]
pub fn exist() -> bool {
    ITEMS.read().unwrap().by_id.len() > 1
}

pub(crate) fn by_id(id: u16) -> Option<&'static Item> {
    let index = id.checked_sub(Item::BUILT_IN_COUNT)?;
    ITEMS.read().unwrap().by_id.get(usize::from(index)).copied()
}

pub(crate) fn by_name(name: &str) -> Option<&'static Item> {
    if !name.contains(':') {
        return None;
    }
    ITEMS.read().unwrap().by_name.get(name).copied()
}

fn jade_marker(item: &Item) -> NbtCompound {
    let mut marker = NbtCompound::new();
    marker.put_string("id", item.registry_key.to_owned());
    marker
}

impl Item {
    /// Every item, those of data packs after the built-in ones.
    pub fn all() -> impl Iterator<Item = &'static Self> {
        (0..=u16::MAX)
            .map_while(Self::from_id)
            .filter(|item| item.id != MISSING_ID)
    }

    /// The vanilla item it works like. That is the item itself if it is a vanilla one.
    #[must_use]
    pub const fn base(&self) -> &Self {
        match self.custom {
            Some(custom) => custom.base,
            None => self,
        }
    }

    /// Whether players use it like the item `vanilla`.
    #[must_use]
    pub const fn works_like(&self, vanilla: &Self) -> bool {
        self.base().id == vanilla.id
    }

    /// The name with its namespace.
    #[must_use]
    pub fn full_name(&self) -> Cow<'static, str> {
        if self.custom.is_some() {
            Cow::Borrowed(self.registry_key)
        } else {
            Cow::Owned(format!("minecraft:{}", self.registry_key))
        }
    }
}

impl ItemStack {
    /// Whether this stands for an item that nothing defines.
    #[must_use]
    pub const fn is_missing(&self) -> bool {
        self.item.id == MISSING_ID
    }

    /// Keeps a saved stack of an item that nothing defines.
    pub(crate) fn missing(count: u8, name: &str, saved: &NbtCompound) -> Self {
        let mut saved = saved.clone();
        // Without the count and the slot, so that equal ones stack.
        saved
            .child_tags
            .retain(|key, _| matches!(&**key, "id" | "components"));
        let mut data = NbtCompound::new();
        data.put_compound(MISSING, saved);
        let mut stack = Self::new(count, by_id(MISSING_ID).unwrap());
        stack.set_data_component(ItemNameImpl::Text(TextComponent::text(name.to_owned())));
        stack.set_data_component(CustomDataImpl::new(data));
        stack
    }

    /// The stack as it was saved while the item existed.
    pub(crate) fn missing_original(&self) -> Option<NbtCompound> {
        if !self.is_missing() {
            return None;
        }
        self.custom_data_compound()?.get_compound(MISSING).cloned()
    }

    /// The stack as a client knows it, which has no custom items.
    #[must_use]
    pub fn for_client(&self) -> Cow<'_, Self> {
        self.for_client_with(item_text::style())
    }

    /// [`Self::for_client`] for the stack and all in it, such as what a bundle holds.
    #[must_use]
    pub fn for_client_with_contents(&self) -> Self {
        let mut shown = self.clone();
        show_to_client(&mut shown);
        shown
    }

    fn for_client_with(&self, style: Option<&ItemTextStyle>) -> Cow<'_, Self> {
        let custom = self.item.custom;
        let style = style.filter(|style| custom.is_some() || style.may_change(self));
        if custom.is_none()
            && style.is_none()
            && !self.patch.iter().any(|(id, _)| NAMING_ITEMS.contains(id))
        {
            return Cow::Borrowed(self);
        }
        let mut patch = custom.map_or_else(Vec::new, |custom| custom.patch.clone());
        for (id, value) in &self.patch {
            set(&mut patch, *id, value.clone());
        }
        let mut before = show_names(&mut patch);
        if let Some(style) = style {
            style.apply(self, &mut patch, &mut before);
        }
        if custom.is_none() && before.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut stack = Self {
            item_count: self.item_count,
            item: self.item.base(),
            patch,
            uid: self.uid,
        };
        let mut data = stack.custom_data_compound().cloned().unwrap_or_default();
        if custom.is_some() {
            data.put_string(CLIENT_MARKER, self.item.registry_key.to_owned());
            if data.get(JADE_MARKER).is_none() {
                data.put_compound(JADE_MARKER, jade_marker(self.item));
            }
        }
        if !before.is_empty() {
            keep(before, &mut data);
        }
        set(
            &mut stack.patch,
            DataComponent::CustomData,
            Some(Box::new(CustomDataImpl::new(data))),
        );
        Cow::Owned(stack)
    }

    /// Calls `change`, which tells if it did, for the texts of this stack and of those in it.
    /// The stack is one for a client then, and [`Self::from_client`] brings the texts back.
    pub fn change_shown_texts(
        &mut self,
        change: &mut dyn FnMut(&mut TextComponent) -> bool,
    ) -> bool {
        let mut before = NbtCompound::new();
        let mut changed = false;
        for (id, value) in &mut self.patch {
            let Some(value) = value else { continue };
            for stack in stacks_in(value.as_mut()) {
                changed |= stack.change_shown_texts(change);
            }
            if !TEXTS.contains(id) {
                continue;
            }
            let data = value.write_data();
            let mut shows_other = false;
            for text in texts_in(value.as_mut()) {
                shows_other |= change(text);
            }
            if shows_other {
                before.put(id.to_name(), data);
            }
        }
        if before.is_empty() {
            return changed;
        }
        keep_in(self, before);
        true
    }

    /// Calls `change`, which tells if it did, for the stacks that are directly in this one.
    pub fn change_stacks_inside(&mut self, change: &mut dyn FnMut(&mut Self) -> bool) -> bool {
        let mut changed = false;
        for value in self
            .patch
            .iter_mut()
            .filter_map(|(_, value)| value.as_mut())
        {
            changed |= change_stacks(value.as_mut(), change);
        }
        changed
    }

    /// Undoes [`Self::for_client`] for a stack that comes from a client, and for those in it.
    #[must_use]
    pub fn from_client(mut self) -> Self {
        for (_, value) in &mut self.patch {
            if let Some(value) = value {
                change_stacks(value.as_mut(), &mut |stack| {
                    *stack = std::mem::replace(stack, ItemStack::EMPTY.clone()).from_client();
                    true
                });
            }
        }
        self.restore_names();
        let Some(item) = self
            .custom_data_compound()
            .and_then(|data| by_name(data.get_string(CLIENT_MARKER)?))
            .filter(|item| item.base() == self.item)
        else {
            return self;
        };
        let mut data = self.custom_data_compound().cloned().unwrap_or_default();
        data.child_tags.remove(CLIENT_MARKER);
        // One that the stack itself has stays
        if data.get_compound(JADE_MARKER) == Some(&jade_marker(item)) {
            data.child_tags.remove(JADE_MARKER);
        }
        let data: Option<Box<dyn DataComponentImpl>> =
            (!data.is_empty()).then(|| Box::new(CustomDataImpl::new(data)) as _);
        set(&mut self.patch, DataComponent::CustomData, data);

        let mut stack = Self::new_with_component(self.item_count, item, Vec::new());
        for (id, value) in self.patch {
            let is_default = match (&value, stack.get_data_component_by_id(id)) {
                (Some(value), Some(default)) => value.equal(default),
                (value, default) => value.is_none() && default.is_none(),
            };
            if !is_default {
                stack.patch.push((id, value));
            }
        }
        stack
    }

    /// Brings back the components that [`remember`] and [`Self::change_shown_texts`] kept.
    fn restore_names(&mut self) {
        let Some(mut data) = self.custom_data_compound().cloned() else {
            return;
        };
        let Some(NbtTag::Compound(named)) = data.child_tags.remove(CLIENT_NAMES) else {
            return;
        };
        for id in NAMING_ITEMS.into_iter().chain(TEXTS).chain(LOOKS) {
            let was = |state: char| named.get(&format!("{state}{}", id.to_name())).is_some();
            if was(ADDED) {
                self.patch.retain(|(other, _)| *other != id);
            } else if was(REMOVED) {
                set(&mut self.patch, id, None);
            } else if let Some(value) = named
                .get(id.to_name())
                .and_then(|value| read_data(id, value))
            {
                set(&mut self.patch, id, Some(value));
            }
        }
        self.patch
            .retain(|(id, _)| *id != DataComponent::CustomData);
        if !data.is_empty() {
            self.set_data_component(CustomDataImpl::new(data));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_component_impl::{
        CustomNameImpl, FoodImpl, IDSet, LockImpl, PotionContentsImpl, Rarity, RarityImpl,
        RepairableImpl, TooltipDisplayImpl, TooltipStyleImpl,
    };
    use crate::item_look::ItemLook;
    use crate::item_stack::ItemStack;
    use puffkin_util::text::color::{Color, NamedColor};

    fn boxed<T: DataComponentImpl + 'static>(value: T) -> Option<Box<dyn DataComponentImpl>> {
        Some(Box::new(value))
    }

    fn name(text: &str) -> ItemNameImpl {
        ItemNameImpl::Text(TextComponent::text(text.to_owned()))
    }

    /// An apple that cannot be eaten.
    fn ruby(id: &str) -> &'static Item {
        let patch = vec![
            (DataComponent::ItemName, boxed(name("Ruby"))),
            (
                DataComponent::MaxStackSize,
                boxed(MaxStackSizeImpl { size: 16 }),
            ),
            (DataComponent::Food, None),
        ];
        add(id, &Item::APPLE, patch, None).unwrap()
    }

    const CLEAN: ItemTextStyle = ItemTextStyle {
        lore_color: Color::Named(NamedColor::Gray),
        lore_italic: false,
        custom_name_italic: true,
        rarity_colors: [
            Color::Named(NamedColor::White),
            Color::Named(NamedColor::Yellow),
            Color::Named(NamedColor::Aqua),
            Color::Named(NamedColor::LightPurple),
        ],
    };

    fn named(text: &str) -> CustomNameImpl {
        CustomNameImpl {
            name: TextComponent::text(text.to_owned()),
        }
    }

    /// What a client gets for a stack. The stack has to come back from it as it is.
    fn shown(stack: &ItemStack, style: &ItemTextStyle) -> ItemStack {
        let shown = stack.for_client_with(Some(style)).into_owned();
        assert!(shown.clone().from_client().are_equal(stack));
        shown
    }

    #[test]
    fn descriptions_get_the_style_that_they_leave_open() {
        let gray = |text: &'static str| TextComponent::text(text).color(CLEAN.lore_color);
        let mut upright = gray("plain");
        upright.0.style.italic = Some(false);
        let mut red = TextComponent::text("red").color_named(NamedColor::Red);
        let mut leaning = TextComponent::text("leaning").italic();
        let part = TextComponent::text("plain").add_child(red.clone());
        let mut stack = ItemStack::new(1, &Item::STONE);
        stack.set_data_component(LoreImpl {
            lines: vec![
                TextComponent::text("plain"),
                red.clone(),
                leaning.clone(),
                part,
            ],
        });

        let lines = |stack: &ItemStack| {
            let lore = stack.get_data_component::<LoreImpl>();
            lore.map(|lore| lore.lines.clone()).unwrap_or_default()
        };
        let styled_part = upright.clone().add_child(red.clone());
        red.0.style.italic = Some(false);
        leaning.0.style.color = Some(CLEAN.lore_color);
        let styled = [upright, red, leaning, styled_part];
        assert_eq!(lines(&shown(&stack, &CLEAN)), styled);

        // Placeholders change it once more
        let mut twice = stack.for_client_with(Some(&CLEAN)).into_owned();
        assert!(twice.change_shown_texts(&mut |text| {
            *text = TextComponent::text("filled");
            true
        }));
        assert!(
            twice
                .for_client_with(Some(&CLEAN))
                .into_owned()
                .from_client()
                .are_equal(&stack)
        );

        stack.set_data_component(LoreImpl {
            lines: styled.to_vec(),
        });
        assert!(matches!(
            stack.for_client_with(Some(&CLEAN)),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn items_without_a_description_are_sent_as_they_are() {
        let mut sword = ItemStack::new(1, &Item::DIAMOND_SWORD);
        sword.set_data_component(named("Dawn"));
        sword.set_data_component(MaxDamageImpl { max_damage: 9 });
        for stack in [ItemStack::new(64, &Item::STONE), sword] {
            assert!(matches!(
                stack.for_client_with(Some(&CLEAN)),
                Cow::Borrowed(_)
            ));
        }
    }

    #[test]
    fn names_get_the_color_of_their_rarity() {
        let red = Color::Named(NamedColor::Red);
        let mut style = CLEAN;
        style.custom_name_italic = false;
        style.rarity_colors[Rarity::Rare as usize] = red;
        let color = |stack: &ItemStack| {
            let shown = shown(stack, &style);
            let name = shown.translated_name();
            assert_eq!(name.clone().get_text(), stack.translated_name().get_text());
            (name.0.style.color, name.0.style.italic)
        };

        let mut sword = ItemStack::new(1, &Item::WOODEN_SWORD);
        assert_eq!(color(&sword), (None, None));
        // It is rare now
        sword.enchant(&crate::Enchantment::SHARPNESS, 1);
        assert_eq!(color(&sword), (Some(red), None));
        sword.set_data_component(named("Dawn"));
        assert_eq!(color(&sword), (Some(red), Some(false)));
        let mut apple = ItemStack::new(1, &Item::APPLE);
        apple.set_data_component(named("Red"));
        assert_eq!(color(&apple), (None, Some(false)));

        // The client looks at the potion instead of the item name
        style.rarity_colors[Rarity::Common as usize] = red;
        let mut potion = ItemStack::new(1, &Item::SPLASH_POTION);
        potion.set_data_component(PotionContentsImpl {
            potion_id: Some(crate::potion::Potion::LONG_SWIFTNESS.id.into()),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        let shown = shown(&potion, &style);
        let name = &shown.get_data_component::<CustomNameImpl>().unwrap().name;
        assert_eq!(name.clone().get_text(), "Splash Potion of Swiftness");
        assert_eq!(
            (name.0.style.color, name.0.style.italic),
            (Some(red), Some(false))
        );
    }

    #[test]
    fn is_its_base_with_other_components() {
        let item = ruby("test:is_its_base");
        assert_eq!(Item::from_registry_key("test:is_its_base"), Some(item));
        assert_eq!(Item::from_id(item.id), Some(item));
        assert_ne!(item, &Item::APPLE);
        assert_eq!(item.base(), &Item::APPLE);
        assert_eq!(item.full_name(), "test:is_its_base");
        assert_eq!(Item::APPLE.full_name(), "minecraft:apple");

        let stack = ItemStack::new(1, item);
        assert_eq!(stack.get_max_stack_size(), 16);
        assert_eq!(stack.translated_name(), name("Ruby").text());
        assert!(stack.get_data_component::<FoodImpl>().is_none());
        // The model is still the one of the base.
        assert_eq!(
            stack.get_data_component::<ItemModelImpl>(),
            ItemStack::new(1, &Item::APPLE).get_data_component()
        );
    }

    #[test]
    fn needs_a_free_name_and_matching_components() {
        let item = ruby("test:free_name");
        assert_eq!(ruby("test:free_name").id, item.id);
        assert!(add("test:free_name", &Item::APPLE, Vec::new(), None).is_err());
        let picture = |picture: &[u8]| Some(Box::from(picture));
        let shiny = |bytes| add("test:shiny", &Item::APPLE, Vec::new(), picture(bytes));
        assert_eq!(shiny(b"a").unwrap(), shiny(b"a").unwrap());
        assert!(shiny(b"b").is_err());
        let sturdy = || {
            vec![(
                DataComponent::MaxDamage,
                boxed(MaxDamageImpl { max_damage: 9 }),
            )]
        };
        assert!(add("test:sturdy_apple", &Item::APPLE, sturdy(), None).is_err());
        assert!(add("test:sturdy_sword", &Item::IRON_SWORD, sturdy(), None).is_ok());
    }

    #[test]
    fn cools_down_on_its_own() {
        let pearl = add("test:pearl", &Item::ENDER_PEARL, Vec::new(), None).unwrap();
        let stack = ItemStack::new(1, pearl);
        let cooldown = stack.get_use_cooldown().unwrap();
        assert_eq!(cooldown.cooldown_group.as_deref(), Some("test:pearl"));
        assert_eq!(cooldown.seconds, 1.0);
    }

    #[test]
    fn clients_get_the_base_and_send_the_item_back() {
        let item = ruby("test:round_trip");
        let mut stack = ItemStack::new(5, item);
        let shown = stack.for_client();
        assert_eq!(shown.item, &Item::APPLE);
        assert_eq!(shown.item_count, 5);
        assert_eq!(shown.get_max_stack_size(), 16);
        assert_eq!(shown.translated_name(), name("Ruby").text());
        assert!(shown.get_data_component::<FoodImpl>().is_none());
        let jade = |stack: &ItemStack| {
            let marker = stack.custom_data_compound()?.get_compound("$jade:stack")?;
            marker.get_string("id").map(str::to_owned)
        };
        assert_eq!(jade(&shown).as_deref(), Some("test:round_trip"));
        assert!(shown.into_owned().from_client().are_equal(&stack));

        // What the stack itself changes comes first, and comes back too.
        let mut other = NbtCompound::new();
        other.put_string("id", "other:ruby".to_owned());
        let mut data = NbtCompound::new();
        data.put_compound("$jade:stack", other);
        stack.set_data_component(CustomDataImpl::new(data));
        stack.set_custom_name("Mine".to_owned());
        stack.set_custom_data("test", "power", NbtTag::Int(3));
        stack.set_data_component(name("Red Ruby"));
        stack.remove_data_component(DataComponent::MaxStackSize);
        let shown = stack.for_client();
        assert_eq!(shown.translated_name(), TextComponent::text("Mine"));
        assert_eq!(shown.get_data_component(), Some(&name("Red Ruby")));
        assert_eq!(shown.get_custom_data("test", "power"), Some(NbtTag::Int(3)));
        assert_eq!(jade(&shown).as_deref(), Some("other:ruby"));
        assert!(shown.into_owned().from_client().are_equal(&stack));
    }

    #[test]
    fn clients_send_back_what_is_inside_of_others() {
        let item = ruby("test:inside");
        let inside = || ItemStack::new(2, item);
        let mut stack = ItemStack::new(1, &Item::CROSSBOW);
        stack.set_data_component(BundleContentsImpl::new(vec![inside()]));
        stack.set_data_component(ContainerImpl {
            items: vec![(3, inside())],
        });
        stack.set_data_component(UseRemainderImpl {
            remainder: Some(inside()),
        });
        stack.set_data_component(SulfurCubeContentImpl { item: inside() });
        stack.set_data_component(PotDecorationsImpl {
            back: Some(inside()),
            left: None,
            right: None,
            front: Some(inside()),
        });
        stack.set_data_component(ChargedProjectilesImpl {
            projectiles: vec![inside().to_nbt().unwrap()],
        });
        let mut shown = stack.clone();
        assert!(show_to_client(&mut shown));
        let for_jade = format!("{:?}", jade_marker(item));
        let shown_nbt = format!("{:?}", shown.to_nbt()).replace(&for_jade, "");
        assert!(shown_nbt.contains(r#""id": String("minecraft:apple")"#));
        assert!(!shown_nbt.contains(r#""id": String("test:inside")"#));
        assert!(!shown.are_equal(&stack));
        assert!(shown.from_client().are_equal(&stack));
    }

    #[test]
    fn clients_can_give_items_with_other_texts_back() {
        let gem = ruby("test:text_gem");
        let repairable = RepairableImpl {
            items: IDSet::IDs(vec![gem].into()),
        };
        let mut sword = ItemStack::new(1, &Item::IRON_SWORD);
        sword.patch = vec![
            (DataComponent::Repairable, boxed(repairable)),
            (
                DataComponent::Lore,
                boxed(LoreImpl {
                    lines: vec![TextComponent::text("%a%"), TextComponent::text("%b%")].into(),
                }),
            ),
        ];
        let mut bundle = ItemStack::new(1, &Item::BUNDLE);
        bundle.patch = vec![
            (
                DataComponent::CustomName,
                boxed(CustomNameImpl {
                    name: TextComponent::text("%a%"),
                }),
            ),
            (
                DataComponent::BundleContents,
                boxed(BundleContentsImpl {
                    items: vec![sword],
                    selected_item: -1,
                }),
            ),
        ];

        let mut shown = bundle.for_client().into_owned();
        assert!(!shown.clone().change_shown_texts(&mut |_| false));
        let mut texts = 0;
        assert!(shown.change_shown_texts(&mut |text| {
            texts += 1;
            let is_a = text.clone().get_text() == "%a%";
            if is_a {
                *text = TextComponent::text("Alex");
            }
            is_a
        }));
        assert_eq!(texts, 3);
        let nbt = format!("{:?}", shown.to_nbt());
        assert_eq!(nbt.matches("Alex").count(), 2, "{nbt}");
        assert!(shown.from_client().are_equal(&bundle));
    }

    #[test]
    fn components_name_the_base() {
        let repaired_by = |item| RepairableImpl {
            items: IDSet::IDs(vec![item].into()),
        };
        let gem = ruby("test:named");
        let patch = vec![(DataComponent::Repairable, boxed(repaired_by(gem)))];
        let sword = add("test:sword", &Item::IRON_SWORD, patch, None).unwrap();
        let sword = ItemStack::new(1, sword);
        let shown = sword.for_client();
        assert_eq!(shown.get_data_component(), Some(&repaired_by(&Item::APPLE)));
        assert!(shown.into_owned().from_client().are_equal(&sword));

        let locked_for = |name: &str| {
            let mut predicate = NbtCompound::new();
            predicate.put_string("items", name.to_owned());
            LockImpl { predicate }
        };
        let mut chest = ItemStack::new(1, &Item::CHEST);
        chest.set_data_component(locked_for("test:named"));
        for _ in 0..2 {
            let shown = chest.for_client();
            assert_eq!(
                shown.get_data_component(),
                Some(&locked_for("minecraft:apple"))
            );
            assert!(shown.into_owned().from_client().are_equal(&chest));
            chest.set_custom_data("test", "power", NbtTag::Int(3));
        }
        chest.set_data_component(locked_for("minecraft:stick"));
        assert!(matches!(chest.for_client(), Cow::Borrowed(_)));
    }

    #[test]
    fn block_entities_show_the_base() {
        let mut ruby = ItemStack::new(2, ruby("test:shown")).to_nbt().unwrap();
        ruby.put_byte("Slot", 1);
        let mut gone = ruby.clone();
        gone.put_string("id", "test:gone_here".to_owned());
        let apple = ItemStack::new(1, &Item::APPLE).to_nbt().unwrap();
        let items = [&ruby, &gone, &apple].map(|item| NbtTag::Compound(item.clone()));
        let mut nbt = NbtCompound::new();
        nbt.put_list("Items", items.to_vec());
        nbt.put_compound("item", ruby.clone());
        nbt.put_compound("other", ruby.clone());
        show_block_entity(&mut nbt);

        let items = nbt.get_list("Items").unwrap();
        let item = |index: usize| items[index].extract_compound().unwrap();
        assert_eq!(item(0).get_string("id"), Some("minecraft:apple"));
        assert_eq!(item(0).get_byte("Slot"), Some(1));
        assert_eq!(item(0).get_int("count"), Some(2));
        assert_eq!(item(1).get_string("id"), Some("minecraft:paper"));
        assert_eq!(item(2), &apple);
        let shown = ItemStack::read_item_stack(nbt.get_compound("item").unwrap()).unwrap();
        assert_eq!(shown.item, &Item::APPLE);
        assert_eq!(shown.translated_name(), name("Ruby").text());
        assert_eq!(nbt.get_compound("other"), Some(&ruby));
    }

    #[test]
    fn dialogs_and_registry_entries_show_the_base() {
        ruby("test:listed");
        let shown = |json: serde_json::Value| {
            let nbt = puffkin_util::text::hover::json_to_nbt(&json);
            let mut nbt = nbt.extract_compound().unwrap().clone();
            let changed = show_items(&mut nbt);
            (changed, nbt)
        };
        let (changed, enchantment) = shown(serde_json::json!({
            "supported_items": ["test:listed", "minecraft:stick"],
            "primary_items": "test:listed",
            "exclusive_set": "test:listed",
        }));
        assert!(changed);
        assert_eq!(
            enchantment.get_list("supported_items").unwrap(),
            ["minecraft:apple", "minecraft:stick"].map(|name| NbtTag::String(name.into()))
        );
        assert_eq!(
            enchantment.get_string("primary_items"),
            Some("minecraft:apple")
        );
        assert_eq!(enchantment.get_string("exclusive_set"), Some("test:listed"));

        let body = |item: serde_json::Value| shown(serde_json::json!({"body": [{"item": item}]}));
        for item in [
            serde_json::json!("test:listed"),
            serde_json::json!({"id": "test:listed", "count": 3}),
        ] {
            let (changed, dialog) = body(item);
            assert!(changed);
            let body = dialog.get_list("body").unwrap()[0].extract_compound();
            let item = body.unwrap().get_compound("item").unwrap();
            let stack = ItemStack::read_item_stack(item).unwrap();
            assert_eq!(stack.item, &Item::APPLE);
            assert_eq!(stack.translated_name(), name("Ruby").text());
        }
        assert!(!body(serde_json::json!({"id": "minecraft:stick"})).0);
        assert!(!shown(serde_json::json!({"items": "#test:gems"})).0);
    }

    #[test]
    fn text_shows_the_base() {
        use puffkin_util::text::click::{ClickEvent, ClickPayload};
        use puffkin_util::text::hover::HoverEvent;

        ruby("test:in_text");
        let hover = |id: &str, components: serde_json::Value| {
            let text = TextComponent::text("x").hover_event(HoverEvent::ShowItem {
                id: id.to_owned().into(),
                count: Some(2),
                components: Some(ItemComponents(components)),
            });
            let version = crate::packet::CURRENT_MC_VERSION;
            let nbt = text.0.to_nbt_tag_for_version(&version);
            let json = text.0.to_json_value_for_version(&version);
            let hover = nbt.extract_compound().unwrap().get_compound("hover_event");
            assert_eq!(
                json["hover_event"]["id"],
                hover.unwrap().get_string("id").unwrap()
            );
            ItemStack::read_item_stack(hover.unwrap()).unwrap()
        };
        let epic = || serde_json::json!({"minecraft:rarity": "epic"});
        let shown = hover("test:in_text", epic());
        assert_eq!((shown.item, shown.item_count), (&Item::APPLE, 2));
        assert_eq!(shown.translated_name(), name("Ruby").text());
        assert_eq!(
            shown.get_data_component::<RarityImpl>().unwrap().rarity,
            Rarity::Epic
        );
        assert_eq!(hover("test:not_in_text", epic()).item, &Item::PAPER);
        assert_eq!(hover("minecraft:stick", epic()).item, &Item::STICK);
        let contents = serde_json::json!([{"id": "test:in_text", "count": 1}]);
        let bundle = hover(
            "minecraft:bundle",
            serde_json::json!({"minecraft:bundle_contents": contents}),
        );
        let inside = bundle.get_data_component::<BundleContentsImpl>().unwrap();
        assert_eq!(inside.items[0].item, &Item::APPLE);

        let click = TextComponent::text("x").click_event(ClickEvent::ShowDialog {
            dialog: ClickPayload(Box::new(
                serde_json::json!({"body": {"item": "test:in_text"}}),
            )),
        });
        let version = crate::packet::CURRENT_MC_VERSION;
        let nbt = format!("{:?}", click.0.to_nbt_tag_for_version(&version));
        assert!(nbt.contains(r#""minecraft:apple""#), "{nbt}");
        let json = click.0.to_json_value_for_version(&version);
        let item = &json["click_event"]["dialog"]["body"]["item"];
        assert_eq!(item["id"], "minecraft:apple");
    }

    #[test]
    fn other_stacks_stay_the_same() {
        let mut stack = ItemStack::new(1, &Item::APPLE);
        stack.set_custom_name("Mine".to_owned());
        assert!(matches!(stack.for_client(), Cow::Borrowed(_)));
        assert!(stack.clone().from_client().are_equal(&stack));

        // An unknown item, or one with another base.
        for (id, base) in [
            ("test:nothing", &Item::APPLE),
            ("test:other_base", &Item::STICK),
        ] {
            if base == &Item::STICK {
                ruby(id);
            }
            let mut data = NbtCompound::new();
            data.put_string(CLIENT_MARKER, id.to_owned());
            let mut stack = ItemStack::new(1, base);
            stack.set_data_component(CustomDataImpl::new(data));
            assert_eq!(stack.from_client().item, base);
        }
    }

    #[test]
    fn looks_hide_the_same_parts_in_the_same_order() {
        use DataComponent::{AttributeModifiers, Enchantments, Trim};

        let look = ItemLook {
            hidden: vec![Trim, AttributeModifiers, Enchantments],
            ..Default::default()
        };
        let hidden = |own: &'static [DataComponent]| {
            let mut stack = ItemStack::new(1, &Item::DIAMOND_SWORD);
            stack.set_data_component(TooltipDisplayImpl {
                hidden_components: own.into(),
                ..Default::default()
            });
            let shown = look.put_on(&stack);
            let display = shown.get_data_component::<TooltipDisplayImpl>();
            display.unwrap().hidden_components.to_vec()
        };
        assert_eq!(hidden(&[]), hidden(&[AttributeModifiers]));
        assert_eq!(hidden(&[]), hidden(&[Enchantments, Trim]));
    }

    #[test]
    fn a_look_comes_off_again() {
        let line = |text: &'static str| TextComponent::text(text);
        let blue = Color::Named(NamedColor::Blue);
        let look = ItemLook {
            name_color: Some(blue),
            lore: vec![line("Rare")],
            hidden: vec![DataComponent::AttributeModifiers],
            tooltip_style: Some("test:rare".to_owned()),
            ..Default::default()
        };
        let plain = ItemStack::new(3, &Item::DIAMOND_SWORD);
        let mut described = ItemStack::new(1, ruby("test:look"));
        described.set_data_component(LoreImpl {
            lines: vec![line("Mine")],
        });
        described.set_data_component(CustomNameImpl {
            name: line("Edge").color_named(NamedColor::Red),
        });
        let mut potion = ItemStack::new(1, &Item::POTION);
        potion.set_data_component(PotionContentsImpl {
            potion_id: Some(crate::potion::Potion::HEALING.id.into()),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
        let mut bare = ItemStack::new(1, &Item::STONE);
        bare.patch.push((DataComponent::Lore, None));

        let shown = |stack: &ItemStack| {
            let shown = look
                .put_on(stack)
                .for_client_with(Some(&CLEAN))
                .into_owned();
            assert!(shown.clone().from_client().are_equal(stack));
            shown
        };
        let lore = |stack: &ItemStack| {
            let lore = stack.get_data_component::<LoreImpl>().unwrap();
            let lines = lore.lines.iter();
            lines
                .map(|line| line.clone().get_text())
                .collect::<Vec<_>>()
        };
        for stack in [&plain, &described, &potion, &bare] {
            let shown = shown(stack);
            let display = shown.get_data_component::<TooltipDisplayImpl>().unwrap();
            assert_eq!(*display.hidden_components, look.hidden);
            let style = shown.get_data_component::<TooltipStyleImpl>().unwrap();
            assert_eq!(style.id, "test:rare");
            assert_eq!(lore(&shown).last().unwrap(), "Rare");
        }
        assert_eq!(lore(&shown(&described)), ["Mine", "Rare"]);

        // The color goes to where the client reads the name, unless that has its own
        let color = |name: &TextComponent| name.0.style.color;
        let name = shown(&plain)
            .get_data_component::<ItemNameImpl>()
            .unwrap()
            .text();
        assert_eq!(color(&name), Some(blue));
        let custom = |stack: &ItemStack| {
            let shown = shown(stack);
            shown
                .get_data_component::<CustomNameImpl>()
                .unwrap()
                .name
                .clone()
        };
        assert_eq!(color(&custom(&potion)), Some(blue));
        assert_eq!(custom(&potion).0.style.italic, Some(false));
        assert_eq!(
            color(&custom(&described)),
            Some(Color::Named(NamedColor::Red))
        );

        let replaced = ItemLook {
            name: Some(line("Rubin")),
            replaces_lore: true,
            ..Default::default()
        };
        let shown = replaced.put_on(&described).for_client().into_owned();
        assert_eq!(lore(&shown), [""; 0]);
        assert_eq!(shown.get_hover_name(), "Rubin");
        assert!(shown.from_client().are_equal(&described));
    }

    #[test]
    fn a_missing_item_is_kept_until_it_is_back() {
        let mut stack = ItemStack::new(3, ruby("test:kept"));
        stack.set_custom_name("Mine".to_owned());
        let saved = stack.to_nbt().unwrap();
        assert_eq!(saved.get_string("id"), Some("test:kept"));

        // The same stack from a time when the item had another name.
        let mut old = saved.clone();
        old.put_string("id", "test:gone".to_owned());
        let mut missing = ItemStack::read_item_stack(&old).unwrap();
        assert!(missing.is_missing());
        assert_eq!(missing.item_count, 3);
        assert_eq!(missing.translated_name(), TextComponent::text("test:gone"));
        assert_eq!(missing.to_nbt(), Some(old.clone()));

        // From another slot.
        let mut slot = old.clone();
        slot.put_byte("Slot", 4);
        let other = ItemStack::read_item_stack(&slot).unwrap();
        assert!(other.are_items_and_components_equal(&missing));

        // Through a creative client, and split.
        missing = missing.for_client().into_owned().from_client();
        let half = missing.split(1);
        assert!(half.are_items_and_components_equal(&missing));
        old.put_int("count", 1);
        assert_eq!(half.to_nbt(), Some(old.clone()));

        ruby("test:gone");
        let back = ItemStack::read_item_stack(&half.to_nbt().unwrap()).unwrap();
        assert_eq!(back.item.registry_key, "test:gone");
        assert_eq!(back.translated_name(), TextComponent::text("Mine"));
    }

    #[test]
    fn unknown_vanilla_items_are_no_missing_items() {
        for id in ["minecraft:no_such_item", "no_such_item"] {
            let mut nbt = NbtCompound::new();
            nbt.put_string("id", id.to_owned());
            assert!(ItemStack::read_item_stack(&nbt).is_none());
        }
    }

    #[test]
    fn templates_keep_custom_and_missing_items() {
        let stack = ItemStack::new(1, ruby("test:template"));
        let template = stack.write_item_stack_template();
        let read = ItemStack::read_item_stack_template(&template).unwrap();
        assert!(read.are_equal(&stack));

        let mut nbt = NbtCompound::new();
        nbt.put_string("id", "test:gone_template".to_owned());
        let template = NbtTag::Compound(nbt);
        let read = ItemStack::read_item_stack_template(&template).unwrap();
        assert!(read.is_missing());
        assert_eq!(read.write_item_stack_template(), template);
    }
}
