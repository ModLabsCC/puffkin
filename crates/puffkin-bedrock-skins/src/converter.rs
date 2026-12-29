//! Gives Bedrock players the converted skin that Java players see.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use puffkin_core::{entity::player::Player, net::bedrock::skin::SkinLogin, server::Server};
use puffkin_protocol::{Property, bedrock::client::Skin};
use rustc_hash::FxHashMap;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::{
    api::{ApiError, SkinApi},
    cache::{SkinCache, appearance},
    lock,
};

const MAX_ATTEMPTS: u32 = 3;
/// Multiplied with the number of attempts so far.
const RETRY_DELAY: Duration = Duration::from_secs(2);

pub struct Converter {
    api: SkinApi,
    cache: SkinCache,
    /// The Bedrock players who are online.
    players: Mutex<FxHashMap<Uuid, Converted>>,
}

struct Converted {
    player: Weak<Player>,
    textures: Option<Arc<Property>>,
}

impl Converter {
    pub fn new(api_url: &str, cache: PathBuf) -> Result<Self, ApiError> {
        Ok(Self {
            api: SkinApi::new(api_url)?,
            cache: SkinCache { folder: cache },
            players: Mutex::default(),
        })
    }

    /// Shows the skin from last time already when the player appears.
    pub async fn login(&self, player: &Player, login: &SkinLogin) {
        if let Some((_, textures)) = self.cache.load(&login.xuid).await {
            player.set_converted_textures(&textures);
        }
    }

    /// Converts the skin that the player joined with.
    pub fn join(self: &Arc<Self>, player: &Arc<Player>, login: Arc<SkinLogin>) {
        // Without a skin of its own, the player looks the same to everyone.
        let Some(skin) = player.own_bedrock_skin() else {
            return;
        };
        let converted = Converted {
            player: Arc::downgrade(player),
            textures: None,
        };
        lock(&self.players).insert(player.gameprofile.id, converted);
        let converter = self.clone();
        let task_player = player.clone();
        player.client.spawn_task(async move {
            tokio::select! {
                () = task_player.client.await_close_interrupt() => {}
                () = converter.convert(&task_player, &skin, &login) => {}
            }
        });
    }

    async fn convert(&self, player: &Arc<Player>, skin: &Skin, login: &SkinLogin) {
        let Some(appearance) = appearance(skin) else {
            return;
        };
        if let Some((last_appearance, textures)) = self.cache.load(&login.xuid).await {
            self.store(player, textures);
            if last_appearance == appearance {
                return;
            }
        }
        let name = &player.gameprofile.name;
        let mut attempt = 1;
        let textures = loop {
            match self.api.convert(login).await {
                Ok(textures) => break textures,
                Err(error) if attempt == MAX_ATTEMPTS => {
                    warn!("Could not convert the skin of {name} for Java players: {error}");
                    return;
                }
                Err(error) => debug!("Converting the skin of {name} again: {error}"),
            }
            tokio::time::sleep(RETRY_DELAY * attempt).await;
            attempt += 1;
        };
        self.store(player, textures.clone());
        if let Err(error) = (self.cache.save(&login.xuid, appearance, &textures)).await {
            warn!("Could not save the converted skin of {name}: {error}");
        }
    }

    /// Lets the next [`Self::tick`] show the textures, unless the player left in the meantime.
    fn store(&self, player: &Arc<Player>, textures: Property) {
        if let Some(converted) = lock(&self.players).get_mut(&player.gameprofile.id)
            && converted.player.ptr_eq(&Arc::downgrade(player))
        {
            converted.textures = Some(Arc::new(textures));
        }
    }

    pub fn leave(&self, player: &Player) {
        lock(&self.players).remove(&player.gameprofile.id);
    }

    /// Shows new skins, and those of players whose skin from a plugin was removed.
    pub fn tick(&self, server: &Server) {
        for player in server.get_all_players() {
            let textures = (lock(&self.players).get(&player.gameprofile.id))
                .and_then(|converted| converted.textures.clone());
            if textures.is_some_and(|textures| player.set_converted_textures(&textures)) {
                player.show_profile_again();
            }
        }
    }
}
