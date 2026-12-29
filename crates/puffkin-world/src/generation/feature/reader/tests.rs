use std::fmt::Debug;
use std::fs;
use std::path::Path;

use serde_json::json;

use super::*;
use crate::generation::feature::configured_features::CONFIGURED_FEATURES;
use crate::generation::feature::placed_features::PLACED_FEATURES;

fn vanilla_files(registry: &str) -> Vec<(String, Value)> {
    fn visit(folder: &Path, prefix: &str, files: &mut Vec<(String, Value)>) {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = format!("{prefix}{}", path.file_stem().unwrap().to_str().unwrap());
            if path.is_dir() {
                visit(&path, &format!("{name}/"), files);
            } else {
                let json = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                files.push((name, json));
            }
        }
    }
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/datapack/data/minecraft/worldgen"
    );
    let mut files = Vec::new();
    visit(&Path::new(folder).join(registry), "", &mut files);
    assert!(!files.is_empty());
    files
}

/// Where the two start to differ, with a bit around it.
fn difference(ours: &impl Debug, built_in: &impl Debug) -> Option<String> {
    let (ours, built_in) = (format!("{ours:?}"), format!("{built_in:?}"));
    if ours == built_in {
        return None;
    }
    let start = ours
        .bytes()
        .zip(built_in.bytes())
        .take_while(|(a, b)| a == b)
        .count()
        .saturating_sub(80);
    let part = |text: &str| text.chars().skip(start).take(240).collect::<String>();
    Some(format!("\n  {}\n  {}", part(&ours), part(&built_in)))
}

/// The build turns the same files into code, separately from the reader.
#[test]
fn vanilla_files_read_like_the_built_in_features() {
    let (providers, biomes) = (HashMap::new(), HashMap::new());
    let reader = FeatureReader::new(&providers, &biomes);
    let mut wrong = Vec::new();
    for (name, json) in vanilla_files("feature") {
        let key = ConfiguredFeatureId::from_name(&name).unwrap();
        match reader.configured_feature(&json) {
            Ok(feature) => {
                if let Some(difference) = difference(&feature, &CONFIGURED_FEATURES[&key]) {
                    wrong.push(format!("feature {name}: {difference}"));
                }
            }
            Err(error) => wrong.push(format!("feature {name}: {error}")),
        }
    }
    for (name, json) in vanilla_files("placed_feature") {
        let key = PlacedFeatureId::from_name(&name).unwrap();
        match reader.placed_feature(&json) {
            Ok(feature) => {
                if let Some(difference) = difference(&feature, &PLACED_FEATURES[&key]) {
                    wrong.push(format!("placed feature {name}: {difference}"));
                }
            }
            Err(error) => wrong.push(format!("placed feature {name}: {error}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_mistake_is_reported_with_its_place() {
    let (providers, biomes) = (HashMap::new(), HashMap::new());
    let reader = FeatureReader::new(&providers, &biomes);
    let error = |json: Value| reader.placed_feature(&json).map(|_| ()).unwrap_err();

    assert_eq!(
        error(json!({"feature": "test:missing", "placement": []})),
        "feature: unknown feature test:missing"
    );
    assert_eq!(
        error(json!({
            "feature": {"type": "minecraft:bamboo", "probability": 2.0},
            "placement": []
        })),
        "feature: probability: expected a value from 0 to 1, but got 2"
    );
    assert_eq!(
        error(json!({"feature": "minecraft:amethyst_geode"})),
        "placement is missing"
    );
}

#[test]
fn named_block_state_providers_come_from_the_packs_first() {
    let state = json!({"type": "simple", "state": "minecraft:stone"});
    let providers = HashMap::from([
        ("test:stone".to_owned(), state),
        ("test:itself".to_owned(), json!("test:itself")),
    ]);
    let biomes = HashMap::new();
    let reader = FeatureReader::new(&providers, &biomes);
    let read = |name: &str| {
        reader.configured_feature(&json!({
            "type": "simple_block",
            "to_place": name,
        }))
    };

    for (name, error) in [
        ("test:stone", None),
        ("flower_plain", None),
        (
            "test:missing",
            Some("to_place: unknown block state provider test:missing"),
        ),
        (
            "test:itself",
            Some("to_place: test:itself: the block state provider test:itself uses itself"),
        ),
    ] {
        assert_eq!(read(name).err().as_deref(), error);
    }
}

#[test]
fn vanilla_carvers_read_like_the_built_in_ones() {
    use puffkin_data::carver::{CANYON, CAVE, CAVE_EXTRA_UNDERGROUND, NETHER_CAVE};

    let files = vanilla_files("carver");
    assert_eq!(files.len(), 4);
    for (name, json) in files {
        let built_in = match name.as_str() {
            "canyon" => CANYON,
            "cave" => CAVE,
            "cave_extra_underground" => CAVE_EXTRA_UNDERGROUND,
            "nether_cave" => NETHER_CAVE,
            other => panic!("{other} is not built in"),
        };
        assert_eq!(
            difference(&carver(&json).unwrap(), &built_in),
            None,
            "{name}"
        );
    }
}
