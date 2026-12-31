use std::fs;

use puffkin_config::{LoadConfiguration, PuffkinConfig, item_text::ItemTextLook};
use puffkin_util::GameMode;
use puffkin_util::text::color::{Color, NamedColor, RGBColor};

#[test]
fn missing_values_are_written_without_resetting_explicit_settings()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("puffkin-config-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir)?;
    let path = dir.join("puffkin.toml");
    fs::write(
        &path,
        "default_gamemode = \"Creative\"\nforce_gamemode = true\naccepts-transfers = false\n",
    )?;

    let config = PuffkinConfig::load(&dir);
    let saved = fs::read_to_string(&path)?;
    fs::remove_dir_all(&dir)?;

    assert_eq!(config.basic.default_gamemode, GameMode::Creative);
    assert!(config.basic.force_gamemode);
    assert!(!config.basic.accepts_transfers);
    let reloaded: PuffkinConfig = toml::from_str(&saved)?;
    assert_eq!(reloaded.basic.default_gamemode, GameMode::Creative);
    assert!(reloaded.basic.force_gamemode);
    assert!(!reloaded.basic.accepts_transfers);
    assert!(saved.contains("default_level_name"));
    Ok(())
}

#[test]
fn an_update_keeps_the_other_values() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("puffkin.toml");
    fs::write(&path, "default_level_name = \"old\"\n")?;

    PuffkinConfig::update(dir.path(), |config| config.basic.white_list = true)?;
    let config = PuffkinConfig::load(dir.path());
    assert!(config.basic.white_list);
    assert_eq!(config.basic.default_level_name, "old");

    let invalid = "default_level_name = \"old\"\ntps = \"fast\"\n";
    fs::write(&path, invalid)?;
    assert!(PuffkinConfig::update(dir.path(), |config| config.basic.white_list = true).is_err());
    assert_eq!(fs::read_to_string(&path)?, invalid);
    Ok(())
}

#[test]
fn invalid_values_do_not_reset_other_fields_in_the_same_table()
-> Result<(), Box<dyn std::error::Error>> {
    let source = r#"
default_gamemode = "Creative"
force_gamemode = true
default_difficulty = "Invalid"
difficulty = peaceful

[networking.java]
max_players = "six"
motd = "Family server"
view_distance = 8

[networking.java.compression]
level = "invalid"
threshold = 512

[logging]
file = latest.log
level = "debug"

[world.chunk]
type = "anvil"

[world.chunk.compression]
algorithm = "ZLib"
level = "six"
"#;
    let dir = std::env::temp_dir().join(format!("puffkin-config-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir)?;
    let path = dir.join("puffkin.toml");
    fs::write(&path, source)?;
    let config = PuffkinConfig::load(&dir);
    let unchanged = fs::read_to_string(&path)?;
    fs::remove_dir_all(&dir)?;

    assert_eq!(config.basic.default_gamemode, GameMode::Creative);
    assert!(config.basic.force_gamemode);
    assert_eq!(
        config.basic.default_difficulty,
        puffkin_util::Difficulty::Normal
    );
    assert_eq!(config.advanced.networking.java.motd, "Family server");
    assert_eq!(config.advanced.networking.java.view_distance.get(), 8);
    assert_eq!(config.advanced.networking.java.max_players, 1000);
    assert_eq!(config.advanced.networking.java.compression.info.level, 4);
    assert_eq!(
        config.advanced.networking.java.compression.info.threshold,
        512
    );
    assert_eq!(config.advanced.logging.level, "debug");
    let puffkin_config::chunk::ChunkConfig::Anvil(anvil) = config.advanced.world.chunk else {
        return Err("the valid Anvil storage format should be retained".into());
    };
    assert_eq!(anvil.compression.level, 6);
    assert!(matches!(
        anvil.compression.algorithm,
        puffkin_config::chunk::Compression::ZLib
    ));
    assert_eq!(unchanged, source);
    Ok(())
}

#[test]
fn item_text_takes_names_and_codes_of_colors() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let source = r##"
[item_text]
lore_color = "#a0a8b8"
lore_italic = "very"

[item_text.rarity]
common = "reset"
uncommon = "mauve"
rare = "dark_red"
"##;
    fs::write(dir.path().join("puffkin.toml"), source)?;
    let config = PuffkinConfig::load(dir.path()).advanced.item_text;
    assert_eq!(config.style, ItemTextLook::Clean);
    assert_eq!(
        config.lore_color,
        Color::Rgb(RGBColor::new(0xa0, 0xa8, 0xb8))
    );
    assert!(!config.lore_italic);
    let rarity = config.rarity;
    let named = [rarity.common, rarity.uncommon, rarity.rare];
    let expected = [NamedColor::White, NamedColor::Yellow, NamedColor::DarkRed];
    assert_eq!(named, expected.map(Color::Named));
    Ok(())
}
