//! Downloads the finished models of personas from Bedrock's servers.

use std::time::Duration;

use puffkin_core::{
    entity::player::bedrock_skin::read_limited, plugin::cache::calculate_hash_for_bytes,
};
use puffkin_protocol::bedrock::client::Skin;
use reqwest::{StatusCode, header::CACHE_CONTROL};

use super::persona::MAX_BYTES;

const URL: &str = "https://persona-secondary.franchise.minecraft-services.net/api/v1.0/profile/xuid/{xuid}/image/ModelBinary";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const TIMEOUT: Duration = Duration::from_secs(5);

pub struct PersonaDownload {
    url: String,
    client: reqwest::Client,
}

impl PersonaDownload {
    /// Uses another address than Mojang's if there is a `url`.
    pub fn new(url: Option<&str>) -> Self {
        Self {
            url: url.unwrap_or(URL).into(),
            client: puffkin_auth::build_client(|builder| {
                builder
                    .connect_timeout(CONNECT_TIMEOUT)
                    .timeout(TIMEOUT)
                    .redirect(reqwest::redirect::Policy::none())
            })
            .unwrap_or_default(),
        }
    }

    /// Returns the glTF file of a player's persona.
    pub async fn fetch(&self, xuid: &str, skin: &Skin) -> Option<Vec<u8>> {
        // A new appearance and `no-cache` avoid the persona that the player had before.
        let appearance = calculate_hash_for_bytes(&skin.geometry_data);
        let url = self.url.replace("{xuid}", xuid);
        let url = format!("{url}?appearance={appearance}");
        let request = self.client.get(url).header(CACHE_CONTROL, "no-cache");
        let response = request.send().await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        read_limited(response, MAX_BYTES).await
    }
}
