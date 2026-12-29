//! Profiles of players who may be offline.

use std::sync::{PoisonError, RwLockWriteGuard};

use arc_swap::ArcSwap;
use puffkin_protocol::Property;
use uuid::Uuid;

use super::Server;
use crate::{
    data::usercache::UserCache,
    entity::player::bedrock_skin::textures,
    net::{
        GameProfile,
        authentication::{fetch_profile_by_uuid, lookup_profile_by_name},
        offline_uuid,
    },
};

/// A profile that is only known by its name, so without a skin.
fn plain_profile(id: Uuid, name: String) -> GameProfile {
    GameProfile {
        id,
        name,
        properties: ArcSwap::default(),
        profile_actions: None,
    }
}

impl Server {
    fn user_cache(&self) -> RwLockWriteGuard<'_, UserCache> {
        (self.data.user_cache.write()).unwrap_or_else(PoisonError::into_inner)
    }

    /// The profile of an online player, or else the one that the profile server has.
    pub async fn fetch_profile_by_name(&self, name: &str) -> Option<GameProfile> {
        if let Some(player) = self.get_player_by_name(name) {
            return Some(player.gameprofile.clone());
        }
        let cached = self.user_cache().get_by_name(name);
        let config = &self.advanced_config.networking.java.authentication;
        if let Ok(Some((id, name))) = lookup_profile_by_name(name, config).await {
            self.user_cache().upsert(id, name.clone());
            let profile = fetch_profile_by_uuid(id, config).await.ok().flatten();
            return Some(profile.unwrap_or_else(|| plain_profile(id, name)));
        }
        if let Some(entry) = cached {
            return Some(plain_profile(entry.uuid, entry.name));
        }
        if self.advanced_config.networking.java.online_mode {
            return None;
        }
        let id = offline_uuid(name);
        self.user_cache().upsert(id, name.to_owned());
        Some(plain_profile(id, name.to_owned()))
    }

    /// [`Self::fetch_profile_by_name`] for a UUID.
    pub async fn fetch_profile_by_id(&self, id: Uuid) -> Option<GameProfile> {
        if let Some(player) = self.get_player_by_uuid(id) {
            return Some(player.gameprofile.clone());
        }
        let config = &self.advanced_config.networking.java.authentication;
        if let Ok(Some(profile)) = fetch_profile_by_uuid(id, config).await {
            self.user_cache().upsert(profile.id, profile.name.clone());
            return Some(profile);
        }
        let entry = self.user_cache().get_by_uuid(id)?;
        Some(plain_profile(entry.uuid, entry.name))
    }

    /// The signed `textures` with the skin of a player.
    pub async fn fetch_textures_of(&self, name: &str) -> Option<Property> {
        let profile = self.fetch_profile_by_name(name).await?;
        textures(&profile.properties.load()).cloned()
    }
}
