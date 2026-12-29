//! Keeps `server.properties` in line with the config, for the plugins and the layer reading it.

use std::{fmt::Write as _, fs, io};

use puffkin_core::server::Server;
use puffkin_util::{text::TextComponent, translation::Locale};

const FILE: &str = "server.properties";
const HEADER: &str = "# For Bukkit plugins. Puffkin sets the values below from its own config.\n";

/// Sets what Puffkin decides and leaves the other lines of a file that is there as they are.
pub fn write(server: &Server) -> io::Result<()> {
    let old = match fs::read(FILE) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        read => Some(read?),
    };
    let new = with_settings(
        old.as_deref().unwrap_or(HEADER.as_bytes()),
        &settings(server),
    );
    if old.as_ref() == Some(&new) {
        return Ok(());
    }
    fs::write(FILE, new)
}

fn settings(server: &Server) -> Vec<(&'static str, String)> {
    let (basic, java) = (
        &server.basic_config,
        &server.advanced_config.networking.java,
    );
    let ip = java.address.ip();
    let mut settings = vec![
        ("allow-flight", basic.allow_flight.to_string()),
        ("force-gamemode", basic.force_gamemode.to_string()),
        ("hardcore", basic.hardcore.to_string()),
        ("level-name", basic.default_level_name.clone()),
        ("max-tick-time", basic.max_tick_time.to_string()),
        (
            "motd",
            TextComponent::from_mini_message(&java.motd).to_legacy_string(Locale::EnUs),
        ),
        ("online-mode", java.online_mode.to_string()),
        (
            "server-ip",
            // Paper leaves it out when it listens everywhere
            if ip.is_unspecified() {
                String::new()
            } else {
                ip.to_string()
            },
        ),
        ("server-port", java.address.port().to_string()),
        ("simulation-distance", java.simulation_distance.to_string()),
        (
            "status-contact-details",
            basic.status_contact_details.clone(),
        ),
        ("view-distance", java.view_distance.to_string()),
    ];
    let pack = &server.advanced_config.resource_pack.java;
    let used = |text: &String| {
        if pack.enabled {
            text.clone()
        } else {
            String::new()
        }
    };
    settings.extend([
        (
            "require-resource-pack",
            (pack.enabled && pack.force).to_string(),
        ),
        ("resource-pack", used(&pack.url)),
        ("resource-pack-prompt", used(&pack.prompt_message)),
        ("resource-pack-sha1", used(&pack.sha1)),
    ]);
    settings
}

fn with_settings(old: &[u8], settings: &[(&str, String)]) -> Vec<u8> {
    // Not text: older versions of Minecraft wrote the file in Latin-1
    let mut lines: Vec<&[u8]> = old
        .strip_suffix(b"\n")
        .unwrap_or(old)
        .split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .collect();
    let written: Vec<(&str, String)> = settings
        .iter()
        .map(|(key, value)| (*key, format!("{key}={}", escaped(value))))
        .collect();
    for (key, line) in &written {
        let is_same = |old: &&[u8]| {
            old.strip_prefix(key.as_bytes())
                .is_some_and(|rest| rest.trim_ascii_start().starts_with(b"="))
        };
        match lines.iter_mut().find(|old| is_same(old)) {
            Some(old) => *old = line.as_bytes(),
            None => lines.push(line.as_bytes()),
        }
    }
    let mut new = lines.join(&b'\n');
    new.push(b'\n');
    new
}

/// Escapes a value as `java.util.Properties` does.
fn escaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for unit in value.encode_utf16() {
        match u8::try_from(unit) {
            Ok(b'\\') => out.push_str("\\\\"),
            Ok(b'\n') => out.push_str("\\n"),
            // Java drops the spaces a value starts with
            Ok(b' ') if out.is_empty() => out.push_str("\\ "),
            Ok(byte @ b' '..=b'~') => out.push(byte.into()),
            _ => {
                let _ = write!(out, "\\u{unit:04X}");
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_replace_their_lines_only() {
        let old = b"#Minecraft server properties\r\nmotd=\xA7aHi\r\nonline-mode = true\r\nonline-mode-x=1\r\nseed=5\r\n";
        let new = with_settings(
            old,
            &[
                ("online-mode", "false".into()),
                ("motd", " \u{a7}a\u{1f600}\\\n=".into()),
                ("hardcore", "true".into()),
            ],
        );
        assert_eq!(
            String::from_utf8_lossy(&new),
            "#Minecraft server properties\nmotd=\\ \\u00A7a\\uD83D\\uDE00\\\\\\n=\n\
             online-mode=false\nonline-mode-x=1\nseed=5\nhardcore=true\n"
        );
    }
}
