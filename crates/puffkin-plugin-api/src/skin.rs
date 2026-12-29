//! Skins of players, for everything that can wear one
//!
//! [`Skin::of_player`] is enough in most cases. Load a skin when it has to stay the same or look
//! right at once:
//!
//! ```rust,ignore
//! let guide = Skin::load_mineskin("https://minesk.in/0123456789abcdef0123456789abcdef").await?;
//! let builder = Skin::load_player("Notch").await?;
//! ```
//!
//! # What is kept
//!
//! A plugin with the permission [`FS_WRITE_DATA`] keeps loaded skins in the file `skins.json` in its
//! folder, others until they unload. So `MineSkin` is asked once for each skin, and Mojang at most
//! once a day for each player. If nobody answers, a player keeps the skin they had

use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    Entity, Result, common::NbtTree, files, permissions::FS_WRITE_DATA,
    persistent_data::string_tree, registry::lock, runtime, world::EntityData,
};

mod mineskin;

const FILE: &str = "skins.json";
/// Players change their skin from time to time
const PLAYER_SKIN_AGE: Duration = Duration::from_hours(24);

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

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

    /// Asks Mojang for the skin of a player and keeps it, see the [module](self)
    ///
    /// # Errors
    ///
    /// If there is no such player or no answer, and the skin has never been loaded before
    pub async fn load_player(name: &str) -> Result<Self> {
        let key = name.to_lowercase();
        let kept = with_kept(|kept| kept.players.get(&key).cloned())?;
        if let Some(kept) = &kept
            && kept.age() < PLAYER_SKIN_AGE
        {
            return Ok(kept.skin());
        }
        match runtime::server()?.find_skin(name.to_owned()).await {
            Some(found) => {
                let loaded = KeptSkin::new(found.value, found.signature);
                let skin = loaded.skin();
                keep(|kept| kept.players.insert(key, loaded))?;
                Ok(skin)
            }
            None => kept
                .map(|kept| kept.skin())
                .ok_or_else(|| format!("Mojang knows no skin of {name} or does not answer")),
        }
    }

    /// Asks [MineSkin](https://mineskin.org) for a skin and keeps it, see the [module](self)
    ///
    /// Takes the address of its page or just the id at the end of it. Only for Wasm plugins with the
    /// permission [`HTTP_OUTBOUND`](crate::permissions::HTTP_OUTBOUND)
    ///
    /// # Errors
    ///
    /// If there is no such skin or no answer
    pub async fn load_mineskin(id: &str) -> Result<Self> {
        let id = mineskin::id(id)?;
        if let Some(kept) = with_kept(|kept| kept.mineskin.get(id).cloned())? {
            return Ok(kept.skin());
        }
        let loaded = mineskin::load(id).await?;
        let skin = loaded.skin();
        keep(|kept| kept.mineskin.insert(id.to_owned(), loaded))?;
        Ok(skin)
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

impl Entity {
    /// Gives a mannequin a skin. Bedrock players see it as well
    ///
    /// Returns `false` for a player, whose skin [`Player::set_skin`](crate::Player::set_skin)
    /// changes
    pub async fn set_mannequin_skin(&self, skin: &Skin) -> bool {
        let data = EntityData::new([("profile", skin.profile())]);
        self.set_data(data).await
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct KeptSkin {
    value: String,
    signature: Option<String>,
    /// In seconds since 1970
    loaded_at: u64,
}

impl KeptSkin {
    fn new(value: String, signature: Option<String>) -> Self {
        Self {
            value,
            signature,
            loaded_at: now(),
        }
    }

    fn age(&self) -> Duration {
        Duration::from_secs(now().saturating_sub(self.loaded_at))
    }

    fn skin(&self) -> Skin {
        Skin::Texture {
            value: self.value.clone(),
            signature: self.signature.clone(),
        }
    }
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// By their names in lower case
    players: BTreeMap<String, KeptSkin>,
    mineskin: BTreeMap<String, KeptSkin>,
}

fn has_files() -> bool {
    let permissions = runtime::metadata().permissions;
    permissions.iter().any(|name| name == FS_WRITE_DATA)
}

fn with_kept<T>(use_it: impl FnOnce(&mut Kept) -> T) -> Result<T> {
    let mut kept = lock(&KEPT);
    if kept.is_none() {
        *kept = Some(if has_files() {
            files::load_json(FILE)?
        } else {
            Kept::default()
        });
    }
    Ok(use_it(kept.get_or_insert_default()))
}

fn keep<T>(change: impl FnOnce(&mut Kept) -> T) -> Result<()> {
    with_kept(|kept| {
        change(kept);
        if has_files() {
            files::save_json(FILE, kept)
        } else {
            Ok(())
        }
    })?
}
