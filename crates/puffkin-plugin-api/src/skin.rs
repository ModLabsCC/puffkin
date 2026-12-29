//! Skins of players, for everything that can wear one

use crate::{common::NbtTree, persistent_data::string_tree};

/// The skin of a player or one of your own
///
/// ```rust,ignore
/// let head = Item::head(&Skin::of_player("Notch")).name("<gold>Notch").build();
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skin {
    /// The skin that the player with this name wears. The game of everyone who sees it looks it up
    Player(String),
    /// A picture on Mojang's servers
    Texture {
        /// The Base64 text that sites such as `MineSkin` call the texture value
        value: String,
        /// Proves that the value is from Mojang. Heads do not need it
        signature: Option<String>,
    },
}

impl Skin {
    /// The skin that the player with this name wears
    #[must_use]
    pub fn of_player(name: impl Into<String>) -> Self {
        Self::Player(name.into())
    }

    /// A skin from its texture value, a Base64 text
    #[must_use]
    pub fn of_texture(value: impl Into<String>) -> Self {
        Self::Texture {
            value: value.into(),
            signature: None,
        }
    }

    /// The value of the component `minecraft:profile`
    pub(crate) fn profile(&self) -> NbtTree {
        match self {
            Self::Player(name) => NbtTree::compound([("name", string_tree(name))]),
            Self::Texture { value, signature } => {
                let signature = signature.as_ref();
                let property = [("name", "textures"), ("value", value)]
                    .into_iter()
                    .chain(signature.map(|signature| ("signature", signature.as_str())))
                    .map(|(key, value)| (key, string_tree(value)));
                let properties = NbtTree::list([NbtTree::compound(property)]);
                NbtTree::compound([("properties", properties)])
            }
        }
    }
}
