//! What plugins add to how an item looks to one player. The item itself stays as it is.

use std::borrow::Cow;

use puffkin_nbt::compound::NbtCompound;
use puffkin_util::text::TextComponent;
use puffkin_util::text::color::Color;

use crate::custom_item::{keep_in, remember, set};
use crate::data_component::DataComponent;
use crate::data_component_impl::{
    CustomNameImpl, DataComponentImpl, ItemNameImpl, LoreImpl, TooltipDisplayImpl, TooltipStyleImpl,
};
use crate::item_stack::ItemStack;
use crate::item_text::{fill, name_from_client};

/// How an item looks to a player, on top of what it has itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemLook {
    /// Shown instead of its name.
    pub name: Option<TextComponent>,
    /// The color of the name where it has none of its own.
    pub name_color: Option<Color>,
    /// Lines below the description of the item.
    pub lore: Vec<TextComponent>,
    /// Leaves out the description of the item itself.
    pub replaces_lore: bool,
    /// What the tooltip leaves out, such as the attack damage.
    pub hidden: Vec<DataComponent>,
    /// The frame of the tooltip in a resource pack. Bedrock has none.
    pub tooltip_style: Option<String>,
}

impl ItemLook {
    /// Adds the look of another plugin. Its lines come last, and what this one has already counts.
    pub fn add(&mut self, other: Self) {
        self.name = self.name.take().or(other.name);
        self.name_color = self.name_color.or(other.name_color);
        self.lore.extend(other.lore);
        self.replaces_lore |= other.replaces_lore;
        self.hidden.extend(other.hidden);
        self.tooltip_style = self.tooltip_style.take().or(other.tooltip_style);
    }

    /// The stack with this look. [`ItemStack::from_client`] brings back the one without it.
    #[must_use]
    pub fn put_on(&self, stack: &ItemStack) -> ItemStack {
        let mut shown = stack.clone();
        let mut before = NbtCompound::new();
        let mut change = |component: Box<dyn DataComponentImpl>| {
            let id = component.get_self_enum();
            remember(&stack.patch, id, &mut before);
            set(&mut shown.patch, id, Some(component));
        };

        if let Some(name) = self.shown_name(stack) {
            change(name);
        }
        let own = stack.get_data_component::<LoreImpl>();
        if !self.lore.is_empty() || (self.replaces_lore && own.is_some()) {
            let own = own.filter(|_| !self.replaces_lore);
            let own = own.map_or(&[][..], |own| &own.lines);
            let lines = own.iter().chain(&self.lore).cloned();
            let lines = lines.take(LoreImpl::MAX_LINES).collect();
            change(Box::new(LoreImpl { lines }));
        }
        if !self.hidden.is_empty() {
            let display = stack.get_data_component::<TooltipDisplayImpl>();
            let mut display = display.cloned().unwrap_or_default();
            let mut hidden = display.hidden_components.into_owned();
            for id in &self.hidden {
                if !hidden.contains(id) {
                    hidden.push(*id);
                }
            }
            // To the client, lists with the same parts are equal, and it remembers one hash for all
            // of them. So there can only be one order.
            hidden.sort_unstable_by_key(|id| id.to_id());
            display.hidden_components = Cow::Owned(hidden);
            change(Box::new(display));
        }
        if let Some(style) = &self.tooltip_style {
            change(Box::new(TooltipStyleImpl { id: style.clone() }));
        }
        if !before.is_empty() {
            keep_in(&mut shown, before);
        }
        shown
    }

    /// The component with the name, if that is another one than before.
    fn shown_name(&self, stack: &ItemStack) -> Option<Box<dyn DataComponentImpl>> {
        let custom = stack.get_data_component::<CustomNameImpl>();
        let from_client = || name_from_client(stack);
        // The client doesn't look at the item name if it has one of those. It writes a custom
        // name in italics.
        let (is_custom, italic) = match (custom, &self.name) {
            (Some(_), None) => (true, None),
            (None, _) if from_client().is_none() => (false, None),
            _ => (true, Some(false)),
        };
        let mut name = self.name.clone().or_else(|| {
            self.name_color?;
            let own = custom.map(|custom| custom.name.clone());
            own.or_else(from_client)
                .or_else(|| Some(stack.get_data_component::<ItemNameImpl>()?.text()))
        })?;
        if !fill(&mut name, self.name_color, italic) && self.name.is_none() {
            return None;
        }
        Some(if is_custom {
            Box::new(CustomNameImpl { name })
        } else {
            Box::new(ItemNameImpl::Text(name))
        })
    }
}
