use super::Player;
use crate::net::{
    authentication::{TextureError, is_texture_url_valid},
    bedrock::BedrockClient,
};
use arc_swap::{ArcSwap, ArcSwapOption};
use base64::prelude::*;
use bytes::Bytes;
use puffkin_config::networking::auth::TextureConfig;
use puffkin_protocol::{
    Property,
    bedrock::client::{CPlayerSkin, Skin},
};
use reqwest::Url;
use serde::Deserialize;
use std::{
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tracing::{debug, warn};
use uuid::Uuid;

const MAX_TEXTURE_BYTES: usize = 1024 * 1024;
const TEXTURE_TIMEOUT: Duration = Duration::from_secs(15);

/// A redirect could lead to a host that the config does not allow.
static TEXTURE_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    puffkin_auth::build_client(|builder| {
        builder
            .timeout(TEXTURE_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
    })
    .unwrap_or_default()
});

// Bit masks for the Java skin pixels that Bedrock requires to be opaque.
// Adapted from Geyser's SkinProvider under the MIT License.
const SKIN_OPAQUE_MASK: &str = "AP//AAAAAAAA//8AAAAAAAD//wAAAAAAAP//AAAAAAAA//8AAAAAAAD//wAAAAAAAP//AAAAAAAA//8AAAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAADwD/D/D/8AAPAP8P8P/wAA8A/w/w//AADwD/D/D/8AAP///////w8A////////DwD///////8PAP///////w8A////////DwD///////8PAP///////w8A////////DwD///////8PAP///////w8A////////DwD///////8PAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAADwD/APAAAAAPAP8A8AAAAA8A/wDwAAAADwD/APAAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAAD/////AAA=";
const LEGACY_SKIN_OPAQUE_MASK: &str = "AP//AAAAAAAA//8AAAAAAAD//wAAAAAAAP//AAAAAAAA//8AAAAAAAD//wAAAAAAAP//AAAAAAAA//8AAAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAAD/////AAAAAP////8AAAAA/////wAAAADwD/D/D/APAPAP8P8P8A8A8A/w/w/wDwDwD/D/D/APAP////////8A/////////wD/////////AP////////8A/////////wD/////////AP////////8A/////////wD/////////AP////////8A/////////wD/////////AA==";

#[derive(Deserialize)]
struct TexturesProperty {
    textures: Textures,
}

#[derive(Deserialize)]
#[serde(rename_all = "UPPERCASE")]
struct Textures {
    skin: Option<Texture>,
    cape: Option<Texture>,
}

#[derive(Deserialize)]
struct Texture {
    url: String,
    metadata: Option<TextureMetadata>,
}

#[derive(Deserialize)]
struct TextureMetadata {
    model: Option<String>,
}

/// What a shown skin was made from: the player's own skin, the `textures` of its profile and
/// whether those show the own skin.
type SkinSource = (Option<Arc<Skin>>, Option<Box<str>>, bool);

/// How Bedrock players see a player.
pub(super) struct BedrockSkin {
    shown: ArcSwap<Skin>,
    /// What `shown` was made from. Held during a refresh, so that only one runs at a time.
    shown_source: tokio::sync::Mutex<SkinSource>,
    /// The skin that the player's own Bedrock client sent.
    own: ArcSwapOption<Skin>,
    /// Whether the player changed the skin after the login, which `converted` was made from.
    changed: AtomicBool,
    /// The `textures` that show the own skin to Java players.
    converted: ArcSwapOption<Property>,
}

impl BedrockSkin {
    pub(super) fn new(player: Uuid, client: Option<&Arc<BedrockClient>>) -> Self {
        let own = client.and_then(|client| client.login_skin()).map(Arc::new);
        Self {
            shown: ArcSwap::new(
                own.clone()
                    .unwrap_or_else(|| Arc::new(default_skin(player))),
            ),
            shown_source: tokio::sync::Mutex::new((own.clone(), None, true)),
            own: ArcSwapOption::new(own),
            changed: AtomicBool::new(false),
            converted: ArcSwapOption::empty(),
        }
    }

    pub(super) fn shown(&self) -> Skin {
        (**self.shown.load()).clone()
    }
}

/// `Standard_Custom` is a shared placeholder. Give fallback skins a stable, per-player
/// identity so Bedrock never sees duplicate skin IDs.
pub(crate) fn default_skin(player: Uuid) -> Skin {
    let mut skin = Skin::steve();
    skin.skin_id = format!("puffkin:{player}");
    skin.full_id.clone_from(&skin.skin_id);
    skin
}

pub(crate) fn textures(properties: &[Property]) -> Option<&Property> {
    properties.iter().find(|p| &*p.name == "textures")
}

impl Player {
    /// The skin that the player's own Bedrock client sent, which only Bedrock players can see.
    pub fn own_bedrock_skin(&self) -> Option<Arc<Skin>> {
        self.bedrock_skin.own.load_full()
    }

    /// Whether everyone sees the own skin of a Bedrock player and not one that a plugin set.
    pub fn shows_own_bedrock_skin(&self) -> bool {
        self.own_bedrock_skin().is_some()
            && self.has_own_textures(&self.gameprofile.properties.load())
    }

    fn has_own_textures(&self, properties: &[Property]) -> bool {
        let converted = self.bedrock_skin.converted.load();
        textures(properties)
            .is_none_or(|shown| (converted.as_ref()).is_some_and(|own| own.value == shown.value))
    }

    /// Sets the signed `textures` with which Java players see the own skin of a Bedrock player.
    /// Returns `false` if nothing changed, because they are already set or a plugin shows another
    /// skin.
    ///
    /// Players see the change after [`Self::show_profile_again`].
    pub fn set_converted_textures(&self, converted: &Property) -> bool {
        let properties = self.gameprofile.properties.load_full();
        let is_set = textures(&properties).is_some_and(|shown| shown.value == converted.value);
        if is_set || !self.has_own_textures(&properties) {
            return false;
        }
        let mut changed = (*properties).clone();
        changed.retain(|p| p.name != converted.name);
        changed.push(converted.clone());
        let previous = self
            .gameprofile
            .properties
            .compare_and_swap(&properties, Arc::new(changed));
        let unchanged = Arc::ptr_eq(&previous, &properties);
        if unchanged {
            (self.bedrock_skin.converted).store(Some(Arc::new(converted.clone())));
        }
        unchanged
    }

    /// Replaces the own skin after the player changed it in the game.
    pub(crate) async fn change_own_bedrock_skin(self: &Arc<Self>, skin: Skin) {
        self.bedrock_skin.changed.store(true, Relaxed);
        self.bedrock_skin.own.store(Some(Arc::new(skin)));
        self.refresh_bedrock_skin().await;
    }

    /// Shows Bedrock players the current skin, which may have to be downloaded first.
    pub(crate) async fn refresh_bedrock_skin(self: &Arc<Self>) {
        let world = self.world();
        let Some(server) = world.server.upgrade() else {
            return;
        };
        if !server.advanced_config.networking.bedrock.enabled {
            return;
        }
        let mut shown_source = self.bedrock_skin.shown_source.lock().await;
        let properties = self.gameprofile.properties.load_full();
        let textures = textures(&properties);
        let source = (
            self.own_bedrock_skin(),
            textures.map(|p| p.value.clone()),
            self.has_own_textures(&properties),
        );
        if *shown_source == source {
            return;
        }
        let config = &server
            .advanced_config
            .networking
            .java
            .authentication
            .textures;
        let skin = match (source.0.as_deref(), textures) {
            (Some(own), Some(textures)) if source.2 => {
                let mut skin = own.clone();
                if !self.bedrock_skin.changed.load(Relaxed) {
                    add_cape(&mut skin, textures, config).await;
                }
                skin
            }
            (_, Some(textures)) => match fetch_skin(textures, config).await {
                Ok(Some(skin)) => skin,
                Ok(None) => return,
                Err(error) => {
                    let name = &self.gameprofile.name;
                    warn!("Bedrock players can't see the skin of {name}: {error}");
                    return;
                }
            },
            (Some(own), None) => own.clone(),
            (None, None) => default_skin(self.gameprofile.id),
        };
        self.bedrock_skin.shown.store(Arc::new(skin));
        *shown_source = source;
        drop(shown_source);

        self.send_bedrock_skin(server.get_all_players());
        // Players who aren't listed only have an entry with a skin while they spawn.
        let world = self.world();
        if !self.tab_list_listed.load(Relaxed)
            && world.entity_tracker.has_entity_with_id(self.entity_id())
        {
            world
                .entity_tracker
                .respawn_entity(&(self.clone() as _), &world);
        }
    }

    fn send_bedrock_skin(&self, players: impl IntoIterator<Item = Arc<Self>>) {
        let mut packet = None;
        for player in players {
            if player.gameprofile.id == self.gameprofile.id {
                continue;
            }
            let Some(client) = player.client.bedrock() else {
                continue;
            };
            let packet = packet.get_or_insert_with(|| {
                let mut data = Vec::new();
                BedrockClient::write_raw_packet(
                    &CPlayerSkin {
                        uuid: self.gameprofile.id,
                        skin: &self.bedrock_skin.shown.load(),
                    },
                    &mut data,
                )
                .map(|()| Bytes::from(data))
            });
            match packet {
                Ok(packet) => client.try_enqueue_packet(packet.clone()),
                Err(error) => {
                    debug!(
                        "Could not write the skin of {}: {error}",
                        self.gameprofile.name
                    );
                    return;
                }
            }
        }
    }
}

fn parse_textures(property: &Property) -> Option<Textures> {
    let json = BASE64_STANDARD.decode(property.value.as_bytes()).ok()?;
    let property: TexturesProperty = serde_json::from_slice(&json).ok()?;
    Some(property.textures)
}

/// Returns `None` if the textures have no skin.
pub(crate) async fn fetch_skin(
    property: &Property,
    config: &TextureConfig,
) -> Result<Option<Skin>, TextureError> {
    let Some(texture) = parse_textures(property).and_then(|textures| textures.skin) else {
        return Ok(None);
    };
    let (width, height, mut rgba) = fetch_texture(&texture.url, config).await?;
    let opaque_mask = BASE64_STANDARD
        .decode(if height == 32 {
            LEGACY_SKIN_OPAQUE_MASK
        } else {
            SKIN_OPAQUE_MASK
        })
        .map_err(|error| TextureError::DecodeError(error.to_string()))?;
    for pixel_index in 0..(width * height) as usize {
        if opaque_mask[pixel_index >> 3] & (1 << (pixel_index & 7)) != 0 {
            rgba[pixel_index * 4 + 3] = u8::MAX;
        }
    }

    let mut skin = Skin::steve();
    skin.set_slim(
        texture
            .metadata
            .is_some_and(|metadata| metadata.model.as_deref() == Some("slim")),
    );
    skin.image_width = width;
    skin.image_height = height;
    skin.skin_data = rgba;
    skin.full_id.clone_from(&texture.url);
    skin.skin_id = texture.url;
    add_cape(&mut skin, property, config).await;
    Ok(Some(skin))
}

/// Gives the skin the cape of the textures. Without one it keeps the cape it has.
async fn add_cape(skin: &mut Skin, property: &Property, config: &TextureConfig) {
    let Some(texture) = parse_textures(property).and_then(|textures| textures.cape) else {
        return;
    };
    let (width, height, rgba) = match fetch_texture(&texture.url, config).await {
        Ok(image) => image,
        Err(error) => {
            warn!(
                "Bedrock players can't see the cape {}: {error}",
                texture.url
            );
            return;
        }
    };
    skin.cape_width = width;
    skin.cape_height = height;
    skin.cape_data = rgba;
    skin.cape_id = texture.url;
    // Clients keep skins by their full ID, so it has to change with the cape.
    skin.full_id = format!("{}{}", skin.skin_id, skin.cape_id);
}

async fn fetch_texture(
    url: &str,
    config: &TextureConfig,
) -> Result<(u32, u32, Vec<u8>), TextureError> {
    let mut url = Url::parse(url).map_err(|_| TextureError::InvalidURL)?;
    is_texture_url_valid(&url, config)?;
    if let Some(other) = &config.url {
        let texture = (url.path_segments()).and_then(|mut path| path.next_back());
        let other = other.replace("{texture}", texture.unwrap_or_default());
        url = Url::parse(&other).map_err(|_| TextureError::InvalidURL)?;
    }
    let response = TEXTURE_CLIENT.get(url).send().await?.error_for_status()?;
    let png = read_limited(response, MAX_TEXTURE_BYTES).await;
    png.and_then(|png| decode_png(&png, 64))
        .filter(|(width, height, _)| *width == 64 && matches!(height, 32 | 64))
        .ok_or(TextureError::InvalidImage)
}

/// Reads the body of a response, unless it is longer than `max_bytes`.
pub async fn read_limited(mut response: reqwest::Response, max_bytes: usize) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > max_bytes {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

/// Decodes a PNG to its size and RGBA pixels, unless one side is longer than `max_side`.
#[must_use]
pub fn decode_png(bytes: &[u8], max_side: u32) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let width = reader.info().width;
    let height = reader.info().height;
    if width > max_side || height > max_side {
        return None;
    }
    let buf_size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; buf_size];
    let output_info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(output_info.buffer_size());

    let rgba = match output_info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for rgb in buf.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], u8::MAX]);
            }
            rgba
        }
        png::ColorType::Grayscale => {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for &gray in &buf {
                rgba.extend_from_slice(&[gray, gray, gray, u8::MAX]);
            }
            rgba
        }
        png::ColorType::GrayscaleAlpha => {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            for ga in buf.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[ga[0], ga[0], ga[0], ga[1]]);
            }
            rgba
        }
        png::ColorType::Indexed => return None,
    };

    if rgba.len() != (width * height * 4) as usize {
        return None;
    }

    Some((width, height, rgba))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        content::Content,
        net::{ClientPlatform, GameProfile, PlayerConfig},
        server::Server,
        test_support::{bedrock_client, bedrock_packets, server_with},
        world::World,
    };
    use puffkin_data::dimension::Dimension;
    use puffkin_protocol::{
        bedrock::server::{login::ClientData, player_skin::SPlayerSkin},
        codec::var_uint::VarUInt,
        packet::Packet,
        serial::PacketRead,
    };
    use puffkin_util::GameMode;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn login_with_skin() -> serde_json::Result<ClientData> {
        serde_json::from_value(serde_json::json!({
            "ClientRandomId": 1, "DeviceOS": 1, "DeviceId": "", "GameVersion": "",
            "LanguageCode": "en_US", "CurrentInputMode": 1, "DefaultInputMode": 1,
            "UIProfile": 0, "ServerAddress": "", "MaxViewDistance": 8,
            "SkinId": "own", "SkinImageWidth": 64, "SkinImageHeight": 64,
            "SkinData": BASE64_STANDARD.encode(vec![9; 64 * 64 * 4]),
            "SkinResourcePatch":
                BASE64_STANDARD.encode(r#"{"geometry":{"default":"geometry.own"}}"#),
            "SkinGeometryData": BASE64_STANDARD.encode(r#"{"format_version":"1.12.0"}"#),
            "SkinGeometryDataEngineVersion": BASE64_STANDARD.encode("1.12.0"),
            "ArmSize": "slim", "PersonaSkin": true,
            "PersonaPieces": [{
                "IsDefault": false, "PackId": "00112233-4455-6677-8899-aabbccddeeff",
                "PieceId": "hair", "PieceType": "persona_hair", "ProductId": ""
            }],
            "PieceTintColors": [{
                "Colors": ["#ff112233", "#0", "#0", "#0"], "PieceType": "persona_hair"
            }],
        }))
    }

    /// Answers with a black texture, 64 pixels high for `/skin` and 32 for the rest.
    pub async fn serve_textures() -> std::io::Result<String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://localhost:{}", listener.local_addr()?.port());
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut request = [0; 1024];
                let read = stream.read(&mut request).await.unwrap_or(0);
                let height = if request[..read].starts_with(b"GET /skin ") {
                    64
                } else {
                    32
                };
                let mut body = Vec::new();
                let mut encoder = png::Encoder::new(&mut body, 64, height);
                encoder.set_color(png::ColorType::Rgba);
                let pixels = vec![0; (64 * height * 4) as usize];
                if let Ok(mut writer) = encoder.write_header() {
                    let _ = writer.write_image_data(&pixels);
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            }
        });
        Ok(url)
    }

    pub fn textures_property(json: &str) -> Property {
        Property {
            name: "textures".into(),
            value: BASE64_STANDARD.encode(json).into(),
            signature: Some("signed".into()),
        }
    }

    pub async fn join(
        server: &Arc<Server>,
        world: &Arc<World>,
        name: &str,
        login: Option<ClientData>,
    ) -> Result<(Arc<BedrockClient>, Arc<Player>), Box<dyn std::error::Error>> {
        let client = bedrock_client(server).await?;
        client.client_data.store(Arc::new(login.map(Arc::new)));
        let player = Arc::new(Player::new(
            Arc::new(ClientPlatform::Bedrock(client.clone())),
            GameProfile {
                id: Uuid::new_v4(),
                name: name.into(),
                properties: ArcSwap::default(),
                profile_actions: None,
            },
            PlayerConfig::default(),
            world,
            GameMode::Survival,
        ));
        assert!(server.admit_player(world, &player));
        Ok((client, player))
    }

    async fn sent_skins(client: &BedrockClient, player: &Player) -> std::io::Result<Vec<Skin>> {
        let mut skins = Vec::new();
        for packet in bedrock_packets(client).await {
            let mut data = packet.as_ref();
            if VarUInt::read(&mut data)?.0 == SPlayerSkin::PACKET_ID as u32 {
                let packet = SPlayerSkin::read(&mut data)?;
                assert_eq!(packet.uuid, player.gameprofile.id);
                assert!(data.is_empty());
                skins.push(packet.skin);
            }
        }
        Ok(skins)
    }

    #[test]
    fn decode_skin_png_works() {
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, 64, 64);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let data = vec![128u8; 64 * 64 * 4];
            writer.write_image_data(&data).unwrap();
        };

        let decoded = decode_png(&png_bytes, 64);
        assert!(decoded.is_some());
        let (width, height, rgba) = decoded.unwrap();
        assert_eq!(width, 64);
        assert_eq!(height, 64);
        assert_eq!(rgba.len(), 64 * 64 * 4);
        assert_eq!(rgba[0], 128);

        // Test invalid dimensions
        let mut invalid_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut invalid_bytes, 32, 32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let data = vec![0u8; 32 * 32 * 4];
            writer.write_image_data(&data).unwrap();
        };
        assert!(decode_png(&invalid_bytes, 31).is_none());
        assert!(decode_png(&[], 64).is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn bedrock_players_see_the_own_skin_unless_a_plugin_sets_another() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            config.networking.bedrock.enabled = true;
            let textures = &mut config.networking.java.authentication.textures;
            textures.allowed_url_domains = vec!["localhost".into()];
        })
        .await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (own_client, player) =
            join(&server, &world, "Wearer", Some(login_with_skin()?)).await?;
        let (viewer, _) = join(&server, &world, "Viewer", None).await?;
        let url = serve_textures().await?;

        let skin = player.bedrock_skin.shown();
        assert_eq!(skin.skin_id, "own");
        assert_eq!(skin.persona_pieces[0].piece_type, 14);
        assert_eq!(skin.piece_tint_colors[0].colors[0], 0xff11_2233u32 as i32);
        assert!(player.shows_own_bedrock_skin());

        let plugin = textures_property(&format!(
            r#"{{"textures":{{"SKIN":{{"url":"{url}/skin"}}}}}}"#
        ));
        let converted = textures_property(&format!(
            r#"{{"textures":{{"SKIN":{{"url":"{url}/skin"}},"CAPE":{{"url":"{url}/cape"}}}}}}"#
        ));
        let properties = &player.gameprofile.properties;
        properties.store(Arc::new(vec![plugin]));
        player.refresh_bedrock_skin().await;
        let [skin] = sent_skins(&viewer, &player)
            .await?
            .try_into()
            .map_err(|_| "one skin")?;
        assert_eq!(skin.skin_id, format!("{url}/skin"));
        assert_eq!((skin.image_height, skin.cape_height), (64, 0));
        assert!(!player.shows_own_bedrock_skin());
        assert!(!player.set_converted_textures(&converted));

        properties.store(Arc::default());
        assert!(player.shows_own_bedrock_skin());
        assert!(player.set_converted_textures(&converted));
        assert!(!player.set_converted_textures(&converted));
        assert!(player.shows_own_bedrock_skin());
        assert_eq!(properties.load()[0].value, converted.value);
        player.refresh_bedrock_skin().await;
        let [skin] = sent_skins(&viewer, &player)
            .await?
            .try_into()
            .map_err(|_| "one skin")?;
        assert_eq!(
            (skin.skin_id.as_str(), skin.arm_size.as_str()),
            ("own", "slim")
        );
        assert_eq!((skin.cape_width, skin.cape_height), (64, 32));
        assert_eq!(skin.cape_id, format!("{url}/cape"));

        player.refresh_bedrock_skin().await;
        assert!(sent_skins(&viewer, &player).await?.is_empty());
        assert!(sent_skins(&own_client, &player).await?.is_empty());

        // The cape belongs to the skin of the login.
        let mut changed = Skin::steve();
        changed.skin_id = "changed".into();
        player.change_own_bedrock_skin(changed).await;
        let [skin] = sent_skins(&viewer, &player)
            .await?
            .try_into()
            .map_err(|_| "one skin")?;
        assert_eq!((skin.skin_id.as_str(), skin.cape_height), ("changed", 0));

        properties.store(Arc::default());
        assert!(player.set_converted_textures(&converted));
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn skins_can_come_from_another_address_than_mojangs() -> TestResult {
        let folder = tempfile::tempdir()?;
        let url = serve_textures().await?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            config.networking.bedrock.enabled = true;
            config.networking.java.authentication.textures.url = Some(format!("{url}/{{texture}}"));
        })
        .await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (_, player) = join(&server, &world, "Wearer", None).await?;
        let (viewer, _) = join(&server, &world, "Viewer", None).await?;
        let shown = "http://textures.minecraft.net/texture/skin";
        let textures = |url: &str| {
            let json = format!(r#"{{"textures":{{"SKIN":{{"url":"{url}"}}}}}}"#);
            Arc::new(vec![textures_property(&json)])
        };

        // The profile still decides which textures are allowed.
        let properties = &player.gameprofile.properties;
        properties.store(textures("http://example.com/texture/skin"));
        player.refresh_bedrock_skin().await;
        assert!(sent_skins(&viewer, &player).await?.is_empty());

        properties.store(textures(shown));
        player.refresh_bedrock_skin().await;
        let [skin] = sent_skins(&viewer, &player)
            .await?
            .try_into()
            .map_err(|_| "one skin")?;
        // Clients know the skin by its real address. Only the parts of a skin that cover others
        // stay transparent in the black texture.
        assert_eq!(skin.skin_id, shown);
        assert_eq!(skin.skin_data[8 * 4..9 * 4], [0, 0, 0, 255]);
        server.shutdown().await;
        Ok(())
    }

    #[tokio::test]
    async fn only_the_latest_skin_of_a_quick_change_is_shown() -> TestResult {
        let folder = tempfile::tempdir()?;
        let server = server_with(&folder, Content::EMPTY, |config| {
            config.networking.bedrock.enabled = true;
        })
        .await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (client, player) = join(&server, &world, "Wearer", Some(login_with_skin()?)).await?;
        let (viewer, _) = join(&server, &world, "Viewer", None).await?;
        // A busy computer must not make the change slow.
        tokio::time::pause();
        for id in ["first", "second"] {
            let mut skin = player.bedrock_skin.shown();
            skin.skin_id = id.into();
            skin.is_trusted = false;
            client.handle_player_skin(
                &player,
                SPlayerSkin {
                    uuid: Uuid::nil(),
                    skin,
                    new_skin_name: String::new(),
                    old_skin_name: String::new(),
                },
            );
            // Gives the server the chance to show the skin too early.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // Long enough for another skin to follow after the cooldown.
        tokio::time::sleep(Duration::from_mins(1)).await;
        let skins = sent_skins(&viewer, &player).await?;
        assert_eq!(skins.len(), 1);
        assert_eq!(skins[0].skin_id, "second");
        assert!(skins[0].is_trusted);
        // The shutdown has time limits for work on other threads.
        tokio::time::resume();
        client.close().await;
        server.shutdown().await;
        Ok(())
    }
}
