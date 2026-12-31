//! How descriptions and names of items look to players where they have no color or style of their
//! own.
//!
//! The client has a look for them as well: dark purple and italic descriptions, italic custom
//! names, and names in the color of the rarity. Without a style here, the client decides.

use std::sync::OnceLock;

use puffkin_nbt::compound::NbtCompound;
use puffkin_util::text::TextComponent;
use puffkin_util::text::color::{Color, NamedColor};

use crate::custom_item::{ComponentPatch, remember, set};
use crate::data_component::DataComponent;
use crate::data_component_impl::{
    BaseColorImpl, CustomNameImpl, DataComponentImpl, ItemNameImpl, LodestoneTrackerImpl, LoreImpl,
    PotionContentsImpl, Rarity, WrittenBookContentImpl,
};
use crate::item::Item;
use crate::item_stack::ItemStack;
use crate::potion::Potion;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemTextStyle {
    pub lore_color: Color,
    pub lore_italic: bool,
    pub custom_name_italic: bool,
    /// From common to epic.
    pub rarity_colors: [Color; 4],
}

static STYLE: OnceLock<ItemTextStyle> = OnceLock::new();

/// Sets the style of all items. It can't change any more after that.
pub fn set_style(style: ItemTextStyle) {
    let _ = STYLE.set(style);
}

#[must_use]
pub fn style() -> Option<&'static ItemTextStyle> {
    STYLE.get()
}

/// The color that the client gives the names of items with this rarity.
const fn client_color(rarity: Rarity) -> Color {
    Color::Named(match rarity {
        Rarity::Common => NamedColor::White,
        Rarity::Uncommon => NamedColor::Yellow,
        Rarity::Rare => NamedColor::Aqua,
        Rarity::Epic => NamedColor::LightPurple,
    })
}

/// Sets what a text leaves open, and tells if that was anything. The texts in it take it over.
pub(crate) fn fill(text: &mut TextComponent, color: Option<Color>, italic: Option<bool>) -> bool {
    let style = &mut text.0.style;
    let is_open =
        (style.color.is_none() && color.is_some()) || (style.italic.is_none() && italic.is_some());
    style.color = style.color.or(color);
    style.italic = style.italic.or(italic);
    is_open
}

impl ItemTextStyle {
    fn rarity_color(&self, rarity: Rarity) -> Color {
        self.rarity_colors[rarity as usize]
    }

    fn colors_names(&self) -> bool {
        use Rarity::{Common, Epic, Rare, Uncommon};
        [Common, Uncommon, Rare, Epic]
            .into_iter()
            .any(|rarity| self.rarity_color(rarity) != client_color(rarity))
    }

    /// Whether a client may have to see another stack than this one. This is a quick check, as most
    /// items have no texts of their own.
    pub(crate) fn may_change(&self, stack: &ItemStack) -> bool {
        self.colors_names()
            || stack.patch.iter().any(|(id, _)| match id {
                DataComponent::Lore => true,
                DataComponent::CustomName => !self.custom_name_italic,
                _ => false,
            })
    }

    /// Writes the style into what a client gets for the `stack`. `before` remembers what was there.
    pub(crate) fn apply(
        &self,
        stack: &ItemStack,
        patch: &mut ComponentPatch,
        before: &mut NbtCompound,
    ) {
        let rarity = stack.get_rarity();
        let color = self.rarity_color(rarity);
        let color = (color != client_color(rarity)).then_some(color);
        let name = if let Some(custom) = stack.get_data_component::<CustomNameImpl>() {
            let italic = (!self.custom_name_italic).then_some(false);
            Some((DataComponent::CustomName, custom.name.clone(), italic))
        } else if color.is_none() {
            None
        } else if let Some(name) = name_from_client(stack) {
            // The client doesn't look at the item name of these.
            Some((DataComponent::CustomName, name, Some(false)))
        } else {
            stack
                .get_data_component::<ItemNameImpl>()
                .map(|name| (DataComponent::ItemName, name.text(), None))
        };
        if let Some((id, mut name, italic)) = name
            && fill(&mut name, color, italic)
        {
            remember(patch, id, before);
            let name = match id {
                DataComponent::CustomName => {
                    Box::new(CustomNameImpl { name }) as Box<dyn DataComponentImpl>
                }
                _ => Box::new(ItemNameImpl::Text(name)),
            };
            set(patch, id, Some(name));
        }

        let Some(lore) = stack.get_data_component::<LoreImpl>() else {
            return;
        };
        let mut lore = lore.clone();
        let is_open = lore.lines.iter_mut().fold(false, |is_open, line| {
            is_open | self.fill_lore(line, (!self.lore_italic).then_some(false))
        });
        if is_open {
            remember(patch, DataComponent::Lore, before);
            set(patch, DataComponent::Lore, Some(Box::new(lore)));
        }
    }

    fn fill_lore(&self, line: &mut TextComponent, italic: Option<bool>) -> bool {
        fill(line, Some(self.lore_color), italic)
    }

    /// A line of a description with all of the style, for clients that don't have to add to it.
    #[must_use]
    pub fn lore_line(&self, mut line: TextComponent) -> TextComponent {
        self.fill_lore(&mut line, Some(self.lore_italic));
        line
    }

    /// Like [`Self::lore_line`] for the name of a stack. None if the client's look is the right one.
    #[must_use]
    pub fn name(&self, stack: &ItemStack, name: &TextComponent) -> Option<TextComponent> {
        let rarity = stack.get_rarity();
        let color = self.rarity_color(rarity);
        let is_custom = stack.get_data_component::<CustomNameImpl>().is_some();
        if color == client_color(rarity) && (!is_custom || self.custom_name_italic) {
            return None;
        }
        let mut name = name.clone();
        let italic = is_custom && self.custom_name_italic;
        fill(&mut name, Some(color), Some(italic));
        Some(name)
    }
}

/// The name that the client works out from other components, for items without a custom one.
#[allow(deprecated, reason = "puffkin-data cannot depend on puffkin-macros")]
pub(crate) fn name_from_client(stack: &ItemStack) -> Option<TextComponent> {
    let translate = |key: String| TextComponent::translate_cross(key.clone(), key, []);
    if let Some(book) = stack.get_data_component::<WrittenBookContentImpl>()
        && !book.title.trim().is_empty()
    {
        return Some(TextComponent::text(book.title.clone()));
    }
    let item = stack.item.base();
    let key = format!("item.minecraft.{}", item.registry_key);
    if [
        &Item::POTION,
        &Item::SPLASH_POTION,
        &Item::LINGERING_POTION,
        &Item::TIPPED_ARROW,
    ]
    .contains(&item)
    {
        let potion = stack.get_data_component::<PotionContentsImpl>()?;
        let name = potion.custom_name.as_deref().or_else(|| {
            let name = Potion::from_id(u8::try_from(potion.potion_id?).ok()?)?.name;
            let longer = name.strip_prefix("long_");
            Some(
                longer
                    .or_else(|| name.strip_prefix("strong_"))
                    .unwrap_or(name),
            )
        });
        return Some(translate(format!(
            "{key}.effect.{}",
            name.unwrap_or("empty")
        )));
    }
    if item == &Item::SHIELD {
        let color = &stack.get_data_component::<BaseColorImpl>()?.color;
        return Some(translate(format!("{key}.{color}")));
    }
    if item == &Item::COMPASS {
        stack.get_data_component::<LodestoneTrackerImpl>()?;
        return Some(translate("item.minecraft.lodestone_compass".to_owned()));
    }
    stack.named_player_head()
}
