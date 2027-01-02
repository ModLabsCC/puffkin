use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use url::Url;

/// Plugin system configuration.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct PluginsConfig {
    /// Whether the plugin system is enabled. If false, no plugins will be loaded.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Whether to watch the plugins directory and automatically hot-reload modified plugins.
    #[toml(default = Self::default().hot_reload)]
    pub hot_reload: bool,
    /// Whether the server asks for confirmation in the console when a plugin requests new permissions.
    #[toml(default = Self::default().ask_permission_confirmation)]
    pub ask_permission_confirmation: bool,
    /// Whether to allow loading unsigned WASM plugins.
    #[toml(default = Self::default().allow_unsigned)]
    pub allow_unsigned: bool,
    /// List of permissions that are globally pre-approved for all plugins (bypassing confirmation).
    #[toml(default = Self::default().allowed_permissions)]
    pub allowed_permissions: Vec<String>,
    /// List of permissions that are globally blocked for all plugins.
    #[toml(default = Self::default().blocked_permissions)]
    pub blocked_permissions: Vec<String>,
    /// Whether host environment variables are inherited into WASI environments by default without explicit permissions.
    #[toml(default = Self::default().inherit_env)]
    pub inherit_env: bool,
    /// Whether network sockets in plugins are restricted to localhost/loopback by default.
    #[toml(default = Self::default().loopback_only)]
    pub loopback_only: bool,
    /// Optional global maximum memory limit in megabytes (MB) per plugin instance.
    /// If not set, memory is only constrained by the host system's available memory.
    #[toml(default = Self::default().max_memory_mb)]
    pub max_memory_mb: Option<u64>,
    /// What the server does when a Wasm plugin crashes: `restart` starts the plugin again, at most
    /// once in five minutes. `stop` stops the server with an error, so that whatever runs it can
    /// start it again. `unload` goes on without the plugin.
    #[toml(default = Self::default().after_crash)]
    pub after_crash: AfterCrash,
    /// Per-plugin configuration and overrides, keyed by plugin name.
    ///
    /// Each entry is named after the plugin it applies to (for example `my_plugin`).
    /// You only need to list the plugins you actually want to configure or override.
    ///
    /// Example:
    ///
    /// ```toml
    /// [plugins.overrides.my_plugin]
    /// enabled = true
    /// allow_unsigned = true
    /// max_memory_mb = 128
    /// allowed_permissions = ["fs.read.data", "fs.write.data"]
    /// blocked_permissions = ["network.outbound"]
    /// loopback_only = true
    ///
    /// [plugins.overrides.my_plugin.environment]
    /// MY_API_KEY = "secret_key"
    /// ```
    #[toml(default = Self::default().overrides)]
    pub overrides: HashMap<String, PluginOverride>,
    /// What this server offers to plugins, such as an API of a hosting platform, keyed by the name
    /// that plugins use for it.
    ///
    /// Example:
    ///
    /// ```toml
    /// [plugins.services.my_cloud]
    /// address = "http://127.0.0.1:8080/network"
    /// permission = "my_cloud.network"
    /// description = "Lets the plugin see and change the network of this server."
    /// secret = "a long random text"
    /// ```
    #[toml(default = Self::default().services)]
    pub services: HashMap<String, ServiceConfig>,
    /// Settings for Bukkit, Spigot and Paper plugins (`.jar` files).
    #[toml(default = Self::default().bukkit)]
    pub bukkit: BukkitConfig,
}

impl PluginsConfig {
    /// What happens when this plugin crashes.
    #[must_use]
    pub fn after_crash_of(&self, plugin: &str) -> AfterCrash {
        self.overrides
            .get(plugin)
            .and_then(|plugin| plugin.after_crash)
            .unwrap_or(self.after_crash)
    }

    pub(crate) fn validate(&self) {
        for (name, service) in &self.services {
            let problem = service.problem();
            assert!(
                problem.is_none(),
                "The service \"{name}\" in plugins.services {}",
                problem.unwrap_or_default()
            );
        }
    }
}

impl Default for PluginsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hot_reload: false,
            ask_permission_confirmation: true,
            allow_unsigned: true,
            allowed_permissions: Vec::new(),
            blocked_permissions: Vec::new(),
            inherit_env: false,
            loopback_only: false,
            max_memory_mb: None,
            after_crash: AfterCrash::default(),
            overrides: HashMap::new(),
            services: HashMap::new(),
            bukkit: BukkitConfig::default(),
        }
    }
}

/// What the server does when a plugin crashes.
#[derive(
    Deserialize, Serialize, Clone, Copy, Debug, PartialEq, Eq, Default, toml_spanner::Toml,
)]
#[serde(rename_all = "lowercase")]
#[toml(rename_all = "lowercase")]
pub enum AfterCrash {
    /// Starts the plugin again, but not over and over.
    #[default]
    Restart,
    /// Stops the server with an error.
    Stop,
    /// Goes on without the plugin.
    Unload,
}

/// Settings for Bukkit, Spigot and Paper plugins, which run on the Open Bukkit Layer.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct BukkitConfig {
    /// Whether to load `.jar` plugins. Java only starts when there is at least one.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Whether to run `.jar` plugins without Java when all of them can be converted to Wasm.
    #[toml(default = Self::default().convert)]
    pub convert: bool,
    /// Whether to download the Open Bukkit Layer into `plugins/openbukkit` when a `.jar` plugin needs it.
    #[toml(default = Self::default().download_layer)]
    pub download_layer: bool,
    /// Whether to download Mojang's server jar into `plugins/openbukkit/minecraft`. Plugins that use
    /// Minecraft's own classes (NMS) need it, and the English texts of translated messages come from it.
    #[toml(default = Self::default().download_minecraft)]
    pub download_minecraft: bool,
}

impl Default for BukkitConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            convert: true,
            download_layer: true,
            download_minecraft: true,
        }
    }
}

/// Something behind an address that plugins only reach with its permission and through Puffkin.
#[derive(Deserialize, Serialize, Clone, Debug, Default, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct ServiceConfig {
    /// Where the service is, as an `http://` or `https://` address. Plugins reach what is below it.
    #[toml(default = Self::default().address)]
    pub address: String,
    /// What a plugin has to ask for to use the service.
    #[toml(default = Self::default().permission)]
    pub permission: String,
    /// What the console says about the permission.
    #[toml(default = Self::default().description)]
    pub description: String,
    /// Puffkin sends this along with each request, so that the service knows that it comes from
    /// here. Plugins never see it.
    #[toml(default = Self::default().secret)]
    pub secret: String,
    /// A path below the address, such as `/saved`. After somebody saved with `/save-all`, the server
    /// itself asks it with `POST` and says who it was. They read the `message` of the answer.
    #[toml(default = Self::default().after_save_all)]
    pub after_save_all: String,
}

impl ServiceConfig {
    /// What is wrong with these settings.
    fn problem(&self) -> Option<&'static str> {
        let has_address = Url::parse(&self.address).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        });
        if !has_address {
            Some("needs an address that starts with http:// or https:// and has no user, ? or #")
        } else if self.permission.is_empty() {
            Some("needs a permission")
        } else if self.secret.trim() != self.secret
            || !self
                .secret
                .bytes()
                .all(|byte| (b' '..=b'~').contains(&byte))
        {
            Some("has a secret with a space at an end, or with other characters than ASCII")
        } else if !is_plain_path(&self.after_save_all) {
            Some("has a path in after_save_all that does not start with /, or that is not plain")
        } else {
            None
        }
    }
}

/// Whether this is empty, or a path that stays below the address it is put behind.
fn is_plain_path(path: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/-_.".contains(&byte);
    path.is_empty() || (path.starts_with('/') && path.bytes().all(is_plain) && !path.contains(".."))
}

/// Settings for a single plugin, letting a server owner turn it off or change
/// its permissions, unsigned execution policy, memory limit, or environment variables.
#[derive(Deserialize, Serialize, Clone, Debug, toml_spanner::Toml)]
#[serde(default)]
#[toml(ignore_unknown_fields, recoverable)]
pub struct PluginOverride {
    /// Whether this specific plugin is enabled. If set to `false`, the plugin will be ignored during loading.
    #[toml(default = Self::default().enabled)]
    pub enabled: bool,
    /// Override whether this plugin is allowed to run if unsigned.
    #[toml(default = Self::default().allow_unsigned)]
    pub allow_unsigned: Option<bool>,
    /// Optional maximum memory limit in megabytes (MB) for this specific plugin.
    /// Overrides the global `max_memory_mb` setting if specified.
    #[toml(default = Self::default().max_memory_mb)]
    pub max_memory_mb: Option<u64>,
    /// Permissions pre-approved specifically for this plugin (skips interactive confirmation).
    #[toml(default = Self::default().allowed_permissions)]
    pub allowed_permissions: Vec<String>,
    /// Additional permissions blocked specifically for this plugin.
    #[toml(default = Self::default().blocked_permissions)]
    pub blocked_permissions: Vec<String>,
    /// Override whether network access is restricted to loopback for this plugin.
    #[toml(default = Self::default().loopback_only)]
    pub loopback_only: Option<bool>,
    /// Override what happens when this plugin crashes, for example `stop` if the server is of no
    /// use without it.
    #[toml(default = Self::default().after_crash)]
    pub after_crash: Option<AfterCrash>,
    /// Custom environment variables passed directly to this plugin's WASI environment.
    #[toml(default = Self::default().environment)]
    pub environment: HashMap<String, String>,
}

impl Default for PluginOverride {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_unsigned: None,
            max_memory_mb: None,
            allowed_permissions: Vec::new(),
            blocked_permissions: Vec::new(),
            loopback_only: None,
            after_crash: None,
            environment: HashMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config() {
        let config = PluginsConfig::default();
        assert!(config.enabled);
        assert!(!config.hot_reload);
        assert!(config.ask_permission_confirmation);
        assert!(config.allow_unsigned);
        assert!(config.allowed_permissions.is_empty());
        assert!(config.blocked_permissions.is_empty());
        assert!(!config.inherit_env);
        assert!(!config.loopback_only);
        assert_eq!(config.max_memory_mb, None);
        assert!(config.overrides.is_empty());
    }

    #[test]
    fn parse_toml_overrides() {
        let toml_str = r#"
            enabled = true
            hot_reload = true
            ask_permission_confirmation = false
            allow_unsigned = false
            allowed_permissions = ["fs:read:data"]
            blocked_permissions = ["network:outbound"]
            inherit_env = true
            loopback_only = true
            max_memory_mb = 256
            after_crash = "unload"

            [overrides.my_plugin]
            enabled = false
            allow_unsigned = true
            max_memory_mb = 128
            allowed_permissions = ["network:tcp"]
            blocked_permissions = ["fs:write:data"]
            loopback_only = false
            after_crash = "stop"

            [overrides.my_plugin.environment]
            API_KEY = "12345"
        "#;

        let config: PluginsConfig = toml::from_str(toml_str).unwrap();
        assert!(config.enabled);
        assert!(config.hot_reload);
        assert!(!config.ask_permission_confirmation);
        assert!(!config.allow_unsigned);
        assert_eq!(config.allowed_permissions, vec!["fs:read:data"]);
        assert_eq!(config.blocked_permissions, vec!["network:outbound"]);
        assert!(config.inherit_env);
        assert!(config.loopback_only);
        assert_eq!(config.max_memory_mb, Some(256));
        assert_eq!(config.after_crash_of("my_plugin"), AfterCrash::Stop);
        assert_eq!(config.after_crash_of("other"), AfterCrash::Unload);

        let override_cfg = config.overrides.get("my_plugin").unwrap();
        assert!(!override_cfg.enabled);
        assert_eq!(override_cfg.allow_unsigned, Some(true));
        assert_eq!(override_cfg.max_memory_mb, Some(128));
        assert_eq!(override_cfg.allowed_permissions, vec!["network:tcp"]);
        assert_eq!(override_cfg.blocked_permissions, vec!["fs:write:data"]);
        assert_eq!(override_cfg.loopback_only, Some(false));
        assert_eq!(override_cfg.environment.get("API_KEY").unwrap(), "12345");
    }

    #[test]
    fn services_need_a_plain_address_and_a_permission() {
        let is_valid = |address: &str, permission: &str, secret: &str| {
            let service = ServiceConfig {
                address: address.to_owned(),
                permission: permission.to_owned(),
                description: String::new(),
                secret: secret.to_owned(),
                after_save_all: String::new(),
            };
            service.problem().is_none()
        };
        for address in [
            "http://127.0.0.1:8080/network",
            "https://example.com",
            "http://[::1]:80/",
        ] {
            assert!(is_valid(address, "cloud.network", ""), "{address}");
        }
        for address in [
            "",
            "127.0.0.1:8080",
            "ws://127.0.0.1",
            "http://user@127.0.0.1",
            "http://127.0.0.1/?server=1",
            "http://127.0.0.1/#top",
        ] {
            assert!(!is_valid(address, "cloud.network", ""), "{address}");
        }
        assert!(!is_valid("http://127.0.0.1", "", ""));
        for secret in ["s3cret==", "a long random text"] {
            assert!(is_valid("http://127.0.0.1", "cloud.network", secret));
        }
        assert!(!is_valid("http://127.0.0.1", "cloud.network", "space "));
        assert!(!is_valid("http://127.0.0.1", "cloud.network", "two\nlines"));
        for path in ["", "/saved", "/build/save-all_2.0"] {
            assert!(is_plain_path(path), "{path}");
        }
        for path in ["saved", "@example.com", "/../other", "/a?b", "/a%2F", "/ä"] {
            assert!(!is_plain_path(path), "{path}");
        }
    }
}
