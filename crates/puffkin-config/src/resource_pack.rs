use puffkin_util::text::TextComponent;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Server resource pack configuration for Java and Bedrock clients.
#[derive(Deserialize, Serialize, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct ResourcePackConfig {
    /// Packs from `PackForge` or from a link, for Java and Bedrock players. The first one goes on
    /// top.
    #[toml(default = Self::default().packs)]
    pub packs: Vec<LinkedPack>,
    /// Where the server gets a list of further packs, which go below those above; leave blank for
    /// none.
    #[toml(default = Self::default().list_url)]
    pub list_url: String,
    /// Where `PackForge` runs.
    #[toml(default = Self::default().packforge_url)]
    pub packforge_url: String,
    /// Java Edition client resource pack configuration.
    #[toml(default = Self::default().java)]
    pub java: JavaResourcePackConfig,
    /// Bedrock Edition client resource pack configuration.
    #[toml(default = Self::default().bedrock)]
    pub bedrock: BedrockResourcePackConfig,
}

impl Default for ResourcePackConfig {
    fn default() -> Self {
        Self {
            packs: Vec::new(),
            list_url: String::new(),
            packforge_url: "https://api.packforge.cc".into(),
            java: JavaResourcePackConfig::default(),
            bedrock: BedrockResourcePackConfig::default(),
        }
    }
}

/// A resource pack that players download from `PackForge` or from a link.
#[derive(Clone, Deserialize, Serialize, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct LinkedPack {
    /// The name of a pack on `PackForge`, instead of the links below.
    #[toml(default)]
    pub packforge: String,
    /// The link to the pack for Java players.
    #[toml(default)]
    pub url: String,
    /// The SHA1 hash (40 characters) of the pack for Java players; leave blank to have the server
    /// download it once.
    #[toml(default)]
    pub sha1: String,
    /// The link to the pack for Bedrock players.
    #[toml(default)]
    pub bedrock_url: String,
    /// Whether players have to accept the pack.
    #[toml(default)]
    pub required: bool,
}

/// Java-specific resource pack configuration. Players also get the packs in the `resource_packs`
/// folder.
#[derive(Deserialize, Serialize, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct JavaResourcePackConfig {
    /// Whether the resource pack system is enabled.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// The URL to the resource pack.
    #[toml(default = Self::default().url)]
    pub url: String,
    /// The SHA1 hash (40 characters) of the resource pack.
    #[toml(default = Self::default().sha1)]
    pub sha1: String,
    /// The text shown to players who are asked to accept the packs; leave blank for none.
    ///
    /// Supports `MiniMessage` tags, for example `<gradient:red:gold>My <bold>server`.
    #[toml(default = Self::default().prompt_message)]
    pub prompt_message: String,
    /// Whether players are forced to accept the resource pack.
    #[toml(default = Self::default().force)]
    pub force: bool,
    /// Where players download the packs in the `resource_packs` folder; leave blank to serve them
    /// from the Java port.
    #[toml(default = Self::default().folder_url)]
    pub folder_url: String,
}

impl JavaResourcePackConfig {
    /// The text shown to players when they are asked to accept the packs.
    #[must_use]
    pub fn prompt(&self) -> Option<TextComponent> {
        (!self.prompt_message.is_empty())
            .then(|| TextComponent::from_mini_message(&self.prompt_message))
    }
}

/// Bedrock-specific configuration (Supports multiple local/remote packs)
#[derive(Deserialize, Serialize, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct BedrockResourcePackConfig {
    /// Whether Bedrock resource packs are enabled.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// If true, players cannot join without accepting packs.
    #[toml(default = Self::default().force)]
    pub force: bool,
    /// List of packs to be sent to the client.
    #[toml(default = Self::default().packs)]
    pub packs: Vec<BedrockPack>,
}

/// Bedrock resource pack manifest configuration entry.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, toml_spanner::Toml)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct BedrockPack {
    /// Unique identifier for the Bedrock pack.
    #[toml(with = toml_spanner::helper::parse_string)]
    pub uuid: Uuid,
    /// Version string of the Bedrock pack.
    pub version: String,
    /// Size of the pack in bytes.
    pub size: u64,
    /// Download URL for remote Bedrock packs.
    pub download_url: String,
    /// Optional filesystem path to the pack file on the server.
    #[serde(default)]
    #[toml(default)]
    pub path: Option<std::path::PathBuf>,
    /// Optional encryption content key for encrypted packs.
    #[serde(default)]
    #[toml(default)]
    pub content_key: String,
    /// Optional sub-pack name inside the archive.
    #[serde(default)]
    #[toml(default)]
    pub sub_pack_name: String,
    /// Optional content identifier.
    #[serde(default)]
    #[toml(default)]
    pub content_id: String,
    /// Whether the pack contains client scripts.
    #[serde(default)]
    #[toml(default)]
    pub has_scripts: bool,
    /// Whether the pack is marked as an addon pack.
    #[serde(default)]
    #[toml(default)]
    pub addon_pack: bool,
    /// Whether Ray Tracing / RTX features are enabled for the pack.
    #[serde(default)]
    #[toml(default)]
    pub rtx_enabled: bool,
}
