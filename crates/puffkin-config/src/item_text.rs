use puffkin_util::text::color::{Color, NamedColor};
use serde::{Deserialize, Serialize};

/// How descriptions and names of items look where they have no color or style of their own.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct ItemTextConfig {
    /// `clean` for the settings below, or `vanilla` for everything as in the original game.
    #[toml(default = Self::default().style)]
    pub style: ItemTextLook,
    /// The color of descriptions, as a name or like `#a0a8b8`. Dark purple in vanilla.
    #[toml(default = Self::default().lore_color, with = color)]
    pub lore_color: Color,
    /// Whether descriptions are italic. They are in vanilla.
    #[toml(default = Self::default().lore_italic)]
    pub lore_italic: bool,
    /// Whether names from an anvil or a plugin are italic. They are in vanilla.
    #[toml(default = Self::default().custom_name_italic)]
    pub custom_name_italic: bool,
    /// The colors of names.
    #[toml(default = Self::default().rarity)]
    pub rarity: RarityColorsConfig,
}

impl Default for ItemTextConfig {
    fn default() -> Self {
        Self {
            style: ItemTextLook::Clean,
            lore_color: Color::Named(NamedColor::Gray),
            lore_italic: false,
            custom_name_italic: true,
            rarity: RarityColorsConfig::default(),
        }
    }
}

/// Reads a color of a text, which can't be the default one.
mod color {
    use puffkin_util::text::color::Color;
    use toml_spanner::{Context, Failed, Item};

    pub fn from_toml<'de>(ctx: &mut Context<'de>, item: &Item<'de>) -> Result<Color, Failed> {
        match crate::toml_adapters::serde_value::from_toml(ctx, item)? {
            Color::Reset => Err(ctx.report_custom_error("a color is needed here", item)),
            color => Ok(color),
        }
    }
}

/// Who decides how the texts of items look.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, toml_spanner::Toml)]
#[serde(rename_all = "lowercase")]
#[toml(rename_all = "lowercase")]
pub enum ItemTextLook {
    /// The settings.
    Clean,
    /// The client.
    Vanilla,
}

/// The colors of names by the rarity of the item. An enchantment makes an item rarer.
#[derive(Deserialize, Serialize, Clone, Copy, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct RarityColorsConfig {
    /// Most items.
    #[toml(default = Self::default().common, with = color)]
    pub common: Color,
    /// Such as a creeper head.
    #[toml(default = Self::default().uncommon, with = color)]
    pub uncommon: Color,
    /// Such as a beacon.
    #[toml(default = Self::default().rare, with = color)]
    pub rare: Color,
    /// Such as a dragon egg.
    #[toml(default = Self::default().epic, with = color)]
    pub epic: Color,
}

impl Default for RarityColorsConfig {
    fn default() -> Self {
        Self {
            common: Color::Named(NamedColor::White),
            uncommon: Color::Named(NamedColor::Yellow),
            rare: Color::Named(NamedColor::Aqua),
            epic: Color::Named(NamedColor::LightPurple),
        }
    }
}
