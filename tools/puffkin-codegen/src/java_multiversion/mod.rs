//! Tables of `puffkin-java-multiversion`: the older versions' packet ids, entity data fields,
//! synced registries and translation keys, and the id remaps from the Via mappings.

mod older_blocks;
mod packet_ids;
mod texts;
mod vanilla;
mod via;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use puffkin_nbt::{Nbt, compound::NbtCompound, serializer::NbtWriteHelperJava, tag::NbtTag};
use serde_json::Value;

use crate::format_code;

/// The current version's extracted data.
const CORE_ASSETS: &str = "../../assets";

/// The older versions' data.
const ASSETS: &str = "../../assets/java_multiversion";

const OUT_DIR: &str = "../../crates/puffkin-java-multiversion/src/generated";

/// Folder name of the current version's data, after the first version that has it.
const CURRENT: &str = "26_4";

fn datapack_dir(folder: &str) -> PathBuf {
    Path::new(vanilla::CACHE_DIR).join(folder)
}

fn tracked_data_path(folder: &str) -> String {
    if folder == CURRENT {
        format!("{CORE_ASSETS}/tracked_data.json")
    } else {
        format!("{ASSETS}/tracked_data/{folder}_tracked_data.json")
    }
}

fn meta_data_type_path(folder: &str) -> String {
    if folder == CURRENT {
        format!("{CORE_ASSETS}/meta_data_type.json")
    } else {
        format!("{ASSETS}/meta_data_type/{folder}_meta_data_type.json")
    }
}

/// Datapack folders sent as one registry per packet (1.20.5+).
const VERSIONS: &[&str] = &[
    "1_21", "1_21_2", "1_21_4", "1_21_5", "1_21_6", "1_21_7", "1_21_9", "1_21_11", "26_1", "26_2",
    "26_3",
];

/// Datapack folder sent as a single registry codec (1.20.2 - 1.20.4).
const CODEC_VERSION: &str = "1_20_2";

/// Datapack folders whose registry codec is part of the login packet (1.16 - 1.20.1).
const LOGIN_CODEC_VERSIONS: &[&str] = &[
    "1_16", "1_16_2", "1_17", "1_18", "1_18_2", "1_19", "1_19_1", "1_19_4", "1_20",
];

/// Datapack folders whose login and respawn packets carry the dimension type (1.16.2 - 1.18.2).
const DIMENSION_TYPE_VERSIONS: &[&str] = &["1_16_2", "1_17", "1_18", "1_18_2"];

/// Datapack folders whose entry order is needed to remap registry ids.
const NAME_VERSIONS: &[&str] = &[
    "1_16", "1_16_2", "1_17", "1_18", "1_18_2", "1_19", "1_19_1", "1_19_4", "1_20", "1_20_2",
    "1_21", "1_21_2", "1_21_4", "1_21_5", "1_21_6", "1_21_7", "1_21_9", "1_21_11", "26_1", "26_2",
    "26_3", CURRENT,
];

/// Same list as core's codegen. A version syncs the ones its datapack has.
const SYNCED_REGISTRIES: &[&str] = &[
    "worldgen/biome",
    "chat_type",
    "trim_pattern",
    "trim_material",
    "wolf_variant",
    "wolf_sound_variant",
    "pig_variant",
    "pig_sound_variant",
    "frog_variant",
    "cat_variant",
    "cat_sound_variant",
    "cow_variant",
    "cow_sound_variant",
    "chicken_variant",
    "chicken_sound_variant",
    "zombie_nautilus_variant",
    "painting_variant",
    "dimension_type",
    "damage_type",
    "jukebox_song",
    "banner_pattern",
    "instrument",
    "enchantment",
    "timeline",
    "dialog",
    "world_clock",
    "test_environment",
    "test_instance",
    "sulfur_cube_archetype",
    "decorated_pot_pattern",
    "block_transformer",
    "worldgen/block_state_provider",
];

/// `assets/tracked_data` folders, newest first, and whether they use Mojang field names.
const ENTITY_DATA_VERSIONS: &[(&str, bool)] = &[
    ("26_3", true),
    ("26_2", true),
    ("26_1", true),
    ("1_21_11", false),
    ("1_21_9", false),
    ("1_21_7", false),
    ("1_21_6", false),
    ("1_21_5", false),
    ("1_21_4", false),
    ("1_21_2", false),
    ("1_21", false),
    ("1_20_5", true),
    ("1_20_3", true),
    ("1_20_2", true),
    ("1_19_4", true),
    ("1_19_3", true),
    ("1_19", true),
    ("1_17", true),
    ("1_16_2", true),
    ("1_16", true),
    ("1_15", true),
    ("1_14", true),
    ("1_13_1", true),
    ("1_13", true),
    ("1_12", true),
    ("1_11_1", true),
    ("1_11", true),
    ("1_10", true),
    ("1_9", true),
];

/// `assets/tracked_data` folders from before 1.9, when fields had a fixed place and a type instead of
/// a serializer. They use the field names of 1.9, and `meaning` marks values with another content.
const WATCHER_VERSIONS: &[&str] = &["1_8", "1_7"];

/// Older serializer names with the same wire format, as 26.4 calls them.
const SERIALIZER_RENAMES: &[(&str, &str)] = &[
    ("integer", "int"),
    ("text_component", "component"),
    ("optional_text_component", "optional_component"),
    ("rotation", "rotations"),
    ("facing", "direction"),
    ("lazy_entity_reference", "optional_living_entity_reference"),
    ("optional_uuid", "optional_living_entity_reference"),
    ("particle_list", "particles"),
    ("optional_int", "optional_unsigned_int"),
    ("entity_pose", "pose"),
    ("oxidation_level", "weathering_copper_state"),
    ("vector_3f", "vector3"),
    ("vector3f", "vector3"),
    ("quaternion_f", "quaternion"),
    ("quaternionf", "quaternion"),
    ("profile", "resolvable_profile"),
    ("arm", "humanoid_arm"),
    ("nbt_compound", "compound_tag"),
];

/// What held the values of a serializer in versions without it. The translator writes those
/// values for the older one.
const SERIALIZER_FALLBACKS: &[(&str, &str)] = &[
    ("humanoid_arm", "byte"),
    ("optional_block_state", "block_state"),
    ("cat_variant", "int"),
    // One mixed color instead of the particles
    ("particles", "int"),
    ("optional_component", "string"),
    ("optional_unsigned_int", "int"),
    ("villager_data", "int"),
];

/// Fields with another name in older versions.
const FIELD_RENAMES: &[(&str, &str)] = &[
    ("MAIN_ARM_ID", "MAIN_ARM"),
    ("PLAYER_MODE_CUSTOMIZATION_ID", "PLAYER_MODEL_PARTS"),
    ("VARIANT", "TYPE"),
    ("VARIANT", "RABBIT_TYPE"),
    ("PARTICLE", "PARTICLE_ID"),
    ("BLOCK_OFFSET", "CUSTOM_BLOCK_OFFSET"),
    ("DATA_EFFECT_PARTICLES", "DATA_EFFECT_COLOR_ID"),
    (
        "DATA_TRANSFORMATION_INTERPOLATION_START_DELTA_TICKS_ID",
        "DATA_INTERPOLATION_START_DELTA_TICKS_ID",
    ),
    (
        "DATA_TRANSFORMATION_INTERPOLATION_DURATION_ID",
        "DATA_INTERPOLATION_DURATION_ID",
    ),
    ("DATA_VARIANT_ID", "DATA_TYPE_ID"),
    ("MOISTNESS_LEVEL", "MOISNTESS_LEVEL"),
];

/// 26.1 fields 1.21.11 lacks, besides those with serializers it lacks. The rest keep their order.
/// TODO more Versions may add fields, but 26.1 is the only one that removed any
const FIELDS_ADDED_IN_26_1: &[&str] = &["AGE_LOCKED", "DATA_VILLAGER_DATA_FINALIZED"];

/// Fields that meant something else up to a version, which 26.4's of the same name must not fill.
const FIELDS_REUSED_SINCE: &[(&str, &str)] = &[("1_10", "DATA_SPECIAL_TYPE_ID")];

/// Fields no field of 26.4 matches, as `field` or `entity.field`, and the `OlderField` that fills
/// them.
const OLDER_FIELDS: &[(&str, &str)] = &[
    ("DATA_SADDLE_ID", "Saddle"),
    ("SADDLED", "Saddle"),
    ("DATA_SWAG_ID", "Carpet"),
    ("HORSE_ARMOR", "HorseArmor"),
    ("DATA_ID_TYPE", "BoatType"),
    ("BOAT_TYPE", "BoatType"),
    ("GUARDIAN_FLAGS", "GuardianFlags"),
    ("HORSE_TYPE", "HorseType"),
    ("SKELETON_TYPE", "SkeletonType"),
    ("DATA_SPECIAL_TYPE_ID", "ZombieType"),
    ("ANGER", "Anger"),
    ("ANGER_TIME", "Anger"),
    ("DATA_REMAINING_ANGER_TIME", "Anger"),
    ("AGGRESSIVE", "Aggressive"),
    ("ARMS_RAISED", "Aggressive"),
    ("DATA_COLOR", "CloudColor"),
    ("PARTICLE_TYPE", "CloudParticle"),
    ("PARTICLE_PARAM_1", "CloudParticleArgument1"),
    ("PARTICLE_PARAM_2", "CloudParticleArgument2"),
    ("mooshroom.DATA_TYPE", "MooshroomType"),
    ("mooshroom.TYPE", "MooshroomType"),
    ("salmon.VARIANT", "SalmonSize"),
    ("DATA_ID_DISPLAY_BLOCK", "DisplayedBlock"),
    ("CUSTOM_BLOCK_ID", "DisplayedBlock"),
    ("DATA_ID_CUSTOM_DISPLAY", "DisplaysBlock"),
    ("CUSTOM_BLOCK_PRESENT", "DisplaysBlock"),
    ("DATA_WOLF_HEALTH_ID", "WolfHealth"),
    ("OCELOT_TYPE", "OcelotType"),
];

/// Fields of `Entity` itself, which every entity starts with.
const BASE_FIELDS: u8 = 8;

/// An entity of every version, for the base fields of entities a version lacks. Not a mob, as only
/// those have a name in 1.7.
const BASE_ENTITY: &str = "item";

struct Field {
    name: String,
    id: u8,
    serializer: String,
    /// Type id and `WatcherMeaning` before 1.9.
    watcher: (u8, &'static str),
}

fn serializer_name(name: &str) -> String {
    SERIALIZER_RENAMES
        .iter()
        .find(|(old, _)| *old == name)
        .map_or(name, |(_, new)| new)
        .to_string()
}

fn watcher_meaning(name: Option<&str>) -> &'static str {
    match name {
        None => "Same",
        Some("shared_flags") => "SharedFlags",
        Some("no_ai") => "NoAi",
        Some("age") => "Age",
        Some("carried_block") => "CarriedBlock",
        Some("quarter_turns") => "QuarterTurns",
        Some("hidden_cape") => "HiddenCape",
        Some(name) => panic!("unknown data watcher meaning {name}"),
    }
}

/// Entity name to its fields, sorted by id.
fn load_tracked(folder: &str) -> HashMap<String, Vec<Field>> {
    let path = tracked_data_path(folder);
    let json: HashMap<String, HashMap<String, Value>> =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    json.into_iter()
        .map(|(entity, fields)| {
            let mut fields: Vec<_> = fields
                .into_iter()
                .map(|(name, field)| Field {
                    name,
                    id: field["id"].as_u64().unwrap() as u8,
                    serializer: serializer_name(field["type"].as_str().unwrap()),
                    watcher: (
                        field["type_id"].as_u64().unwrap() as u8,
                        watcher_meaning(field.get("meaning").and_then(Value::as_str)),
                    ),
                })
                .collect();
            fields.sort_by_key(|f| f.id);
            (entity, fields)
        })
        .collect()
}

/// The fields of `entity`, or of the entity it was in versions without it.
fn fields_of<'a>(tracked: &'a HashMap<String, Vec<Field>>, entity: &str) -> Option<&'a [Field]> {
    let older = match entity {
        "splash_potion" | "lingering_potion" => "potion",
        "zombified_piglin" => "zombie_pigman",
        _ if entity.ends_with("_chest_boat") || entity.ends_with("_chest_raft") => "chest_boat",
        _ if entity.ends_with("_boat") || entity.ends_with("_raft") => "boat",
        // Types of one entity before 1.11, drowned new in 1.13 and cats split off in 1.14
        "drowned" | "husk" | "zombie_villager" => "zombie",
        "stray" | "wither_skeleton" => "skeleton",
        "donkey" | "mule" | "skeleton_horse" | "zombie_horse" => "horse",
        "elder_guardian" => "guardian",
        "cat" => "ocelot",
        "trader_llama" => "llama",
        _ => entity,
    };
    tracked
        .get(entity)
        .or_else(|| tracked.get(older))
        .map(Vec::as_slice)
}

/// Client id of a serializer, or of the one that held its values before.
fn serializer_id(serializers: &HashMap<String, i64>, name: &str) -> Option<i64> {
    serializers.get(name).copied().or_else(|| {
        let (_, older) = SERIALIZER_FALLBACKS.iter().find(|(new, _)| *new == name)?;
        serializers.get(*older).copied()
    })
}

fn load_serializers(folder: &str) -> HashMap<String, i64> {
    let path = meta_data_type_path(folder);
    let json: HashMap<String, i64> =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    json.into_iter()
        .map(|(name, id)| (serializer_name(&name), id))
        .collect()
}

/// Field ids of `older` by field id of `newer`, for one entity.
fn step_fields(
    newer: &[Field],
    older: &[Field],
    same_names: bool,
    older_serializers: &HashMap<String, i64>,
    entity: &str,
) -> HashMap<u8, u8> {
    if same_names {
        return newer
            .iter()
            .filter_map(|n| {
                let serializer = serializer_id(older_serializers, &n.serializer)?;
                let o = older.iter().find(|o| {
                    (o.name == n.name
                        || FIELD_RENAMES.contains(&(n.name.as_str(), o.name.as_str())))
                        && older_serializers.get(&o.serializer) == Some(&serializer)
                })?;
                Some((n.id, o.id))
            })
            .collect();
    }
    // Between Mojang and Yarn names (26.1 to 1.21.11, 1.21 to 1.20.5): only added fields differ
    let kept: Vec<_> = newer
        .iter()
        .filter(|n| {
            !FIELDS_ADDED_IN_26_1.contains(&n.name.as_str())
                && older_serializers.contains_key(&n.serializer)
        })
        .collect();
    assert!(
        kept.len() == older.len()
            && kept
                .iter()
                .zip(older)
                .all(|(n, o)| n.serializer == o.serializer),
        "entity data of {entity} does not line up between Mojang and Yarn names"
    );
    kept.iter().zip(older).map(|(n, o)| (n.id, o.id)).collect()
}

/// Takes the ids in `state` from the fields of `newer` to those of `older`.
fn step_entities(
    state: &mut HashMap<&str, Vec<Option<u8>>>,
    newer: &HashMap<String, Vec<Field>>,
    older: &HashMap<String, Vec<Field>>,
    step: impl Fn(&str, &[Field], &[Field]) -> HashMap<u8, u8>,
) {
    for (&entity, ids) in state {
        let (step, count) = match (fields_of(newer, entity), fields_of(older, entity)) {
            (Some(n), Some(o)) => (step(entity, n, o), usize::MAX),
            // The client spawns another entity; only the base fields carry over
            _ => (
                step(entity, &newer[BASE_ENTITY], &older[BASE_ENTITY]),
                usize::from(BASE_FIELDS),
            ),
        };
        for (i, id) in ids.iter_mut().enumerate() {
            *id = id
                .filter(|_| i < count)
                .and_then(|id| step.get(&id).copied());
        }
    }
}

/// `OlderFields` of a version: the fields `state` leaves empty that have a value of their own. Before
/// 1.9 with the watcher type in place of the serializer.
fn older_fields(
    state: &HashMap<&str, Vec<Option<u8>>>,
    entities: &[String],
    tracked: &HashMap<String, Vec<Field>>,
    kind: impl Fn(&Field) -> i64,
) -> String {
    let mut out = String::from("&[");
    for entity in entities {
        for field in fields_of(tracked, entity).unwrap_or_default() {
            let full_name = format!("{entity}.{}", field.name);
            let older = OLDER_FIELDS
                .iter()
                .find(|(name, _)| *name == field.name || *name == full_name);
            if let Some((_, older)) = older
                && !state[entity.as_str()].contains(&Some(field.id))
            {
                let (id, kind) = (field.id, kind(field));
                let _ = write!(out, "({entity:?}, OlderField::{older}, {id}, {kind}),");
            }
        }
    }
    out.push(']');
    out
}

/// Per client version: serializer ids and field ids by 26.4's, 255 / -1 where the client lacks them.
fn entity_data_tables() -> String {
    let current = load_tracked(CURRENT);
    let current_serializers = load_serializers(CURRENT);
    let mut current_serializer_names: Vec<_> = current_serializers.iter().collect();
    current_serializer_names.sort_by_key(|(_, id)| **id);

    let mut entities: Vec<_> = current.keys().cloned().collect();
    entities.sort();
    // 26.4 field id to the id in the version processed last
    let mut state: HashMap<&str, Vec<Option<u8>>> = entities
        .iter()
        .map(|e| {
            let len = current[e].last().map_or(0, |f| usize::from(f.id) + 1);
            (e.as_str(), (0..len).map(|id| Some(id as u8)).collect())
        })
        .collect();

    let mut out = String::new();
    let mut newer = current;
    let mut newer_mojang = true;
    for &(folder, mojang) in ENTITY_DATA_VERSIONS {
        let older = load_tracked(folder);
        let older_serializers = load_serializers(folder);
        step_entities(&mut state, &newer, &older, |entity, n, o| {
            let mut ids = step_fields(n, o, newer_mojang == mojang, &older_serializers, entity);
            ids.retain(|_, id| {
                !o.iter().any(|field| {
                    field.id == *id && FIELDS_REUSED_SINCE.contains(&(folder, field.name.as_str()))
                })
            });
            ids
        });

        let serializers: Vec<i64> = current_serializer_names
            .iter()
            .map(|(name, _)| serializer_id(&older_serializers, name).unwrap_or(-1))
            .collect();
        let _ = write!(
            out,
            "pub static ENTITY_DATA_{}: EntityDataTables = EntityDataTables {{ serializers: &{serializers:?}, fields: &[",
            folder.to_uppercase()
        );
        for entity in &entities {
            let ids: Vec<u8> = state[entity.as_str()]
                .iter()
                .map(|id| id.unwrap_or(u8::MAX))
                .collect();
            let _ = write!(out, "({entity:?}, &{ids:?}),");
        }
        let _ = writeln!(
            out,
            "], older: {} }};",
            older_fields(&state, &entities, &older, |field| older_serializers
                [&field.serializer])
        );
        newer = older;
        newer_mojang = mojang;
    }

    for folder in WATCHER_VERSIONS {
        let older = load_tracked(folder);
        step_entities(&mut state, &newer, &older, |_, n, o| {
            n.iter()
                .filter_map(|n| Some((n.id, o.iter().find(|o| o.name == n.name)?.id)))
                .collect()
        });
        let _ = write!(out, "pub static WATCHER_{folder}: WatcherFields = &[");
        for entity in &entities {
            let _ = write!(out, "({entity:?}, &[");
            let client_fields = fields_of(&older, entity).unwrap_or(&older[BASE_ENTITY]);
            for id in &state[entity.as_str()] {
                let field = id.and_then(|id| client_fields.iter().find(|f| f.id == id));
                let _ = match field {
                    Some(Field {
                        id,
                        watcher: (type_id, meaning),
                        ..
                    }) => write!(
                        out,
                        "Some(WatcherField {{ header: {}, meaning: WatcherMeaning::{meaning} }}),",
                        type_id << 5 | id
                    ),
                    None => write!(out, "None,"),
                };
            }
            let _ = write!(out, "]),");
        }
        let _ = writeln!(
            out,
            "];\npub static OLDER_{folder}: OlderFields = {};",
            older_fields(&state, &entities, &older, |field| field.watcher.0.into())
        );
        newer = older;
    }
    out
}

fn json_to_nbt_tag(v: &Value) -> NbtTag {
    match v {
        Value::Null => NbtTag::End,
        Value::Bool(b) => NbtTag::Byte(i8::from(*b)),
        Value::Number(num) => {
            if let Some(i) = num.as_i64() {
                i32::try_from(i).map_or(NbtTag::Long(i), NbtTag::Int)
            } else if let Some(f) = num.as_f64() {
                NbtTag::Double(f)
            } else {
                NbtTag::Int(0)
            }
        }
        Value::String(s) => NbtTag::String(s.clone().into()),
        Value::Array(arr) => NbtTag::List(arr.iter().map(json_to_nbt_tag).collect()),
        Value::Object(obj) => {
            let mut compound = NbtCompound::new();
            for (k, val) in obj {
                compound.put(k, json_to_nbt_tag(val));
            }
            NbtTag::Compound(compound)
        }
    }
}

/// `(registry, [(entry, element)])` in core's order: sorted file names, `raw` chat type last.
fn load_version(folder: &str) -> Vec<(&'static str, Vec<(String, NbtTag)>)> {
    let base = datapack_dir(folder).join("data/minecraft");
    let mut registries = Vec::new();
    for &reg_name in SYNCED_REGISTRIES {
        let Ok(dir) = fs::read_dir(base.join(reg_name)) else {
            continue;
        };
        let mut paths: Vec<_> = dir
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
            .collect();
        paths.sort();

        let mut entries = Vec::new();
        for path in paths {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            let content = fs::read_to_string(&path).unwrap();
            let value: Value = serde_json::from_str(&content).unwrap();
            entries.push((stem, json_to_nbt_tag(&value)));
        }
        // Puffkin sends raw chat messages with this type
        if reg_name == "chat_type" {
            let raw = serde_json::json!({
                "chat": { "translation_key": "%s", "parameters": ["content"] },
                "narration": { "translation_key": "%s says %s", "parameters": ["sender", "content"] }
            });
            entries.push(("raw".to_string(), json_to_nbt_tag(&raw)));
        }
        if !entries.is_empty() {
            registries.push((reg_name, entries));
        }
    }
    registries
}

fn into_compound(tag: NbtTag) -> NbtCompound {
    let NbtTag::Compound(compound) = tag else {
        panic!("expected a compound registry entry");
    };
    compound
}

/// `tag` as network NBT. Most registry entries are compounds, block transformers are lists.
fn network_nbt(tag: NbtTag) -> Vec<u8> {
    let mut bytes = Vec::new();
    tag.serialize(&mut NbtWriteHelperJava::new(&mut bytes))
        .unwrap();
    bytes
}

/// `{ "minecraft:<registry>": { type, value: [{ name, id, element }] } }`, from 1.16.2.
fn registry_codec(folder: &str) -> NbtCompound {
    let mut codec = NbtCompound::new();
    for (reg_name, entries) in load_version(folder) {
        let key = format!("minecraft:{reg_name}");
        let value = entries
            .into_iter()
            .enumerate()
            .map(|(id, (entry, element))| {
                let mut e = NbtCompound::new();
                e.put("name", NbtTag::String(format!("minecraft:{entry}").into()));
                e.put("id", NbtTag::Int(id as i32));
                e.put("element", element);
                NbtTag::Compound(e)
            })
            .collect();
        let mut registry = NbtCompound::new();
        registry.put("type", NbtTag::String(key.clone().into()));
        registry.put("value", NbtTag::List(value));
        codec.put(&key, NbtTag::Compound(registry));
    }
    codec
}

/// `{ dimension: [{ name, ..element }] }`, before 1.16.2.
fn dimension_codec(folder: &str) -> NbtCompound {
    let dimensions = load_version(folder)
        .into_iter()
        .filter(|(reg_name, _)| *reg_name == "dimension_type")
        .flat_map(|(_, entries)| entries)
        .map(|(entry, element)| {
            let mut element = into_compound(element);
            element.put("name", NbtTag::String(format!("minecraft:{entry}").into()));
            NbtTag::Compound(element)
        })
        .collect();
    let mut codec = NbtCompound::new();
    codec.put("dimension", NbtTag::List(dimensions));
    codec
}

/// Login codecs and dimension types, as named NBT like the packets before 1.20.2 send it.
fn login_tables() -> String {
    let mut out = String::new();
    for folder in LOGIN_CODEC_VERSIONS {
        let codec = if *folder == "1_16" {
            dimension_codec(folder)
        } else {
            registry_codec(folder)
        };
        let _ = writeln!(
            out,
            "pub static LOGIN_CODEC_{}: &[u8] = {};",
            folder.to_uppercase(),
            byte_literal(&Nbt::from(codec).write())
        );
    }
    for folder in DIMENSION_TYPE_VERSIONS {
        let _ = write!(
            out,
            "pub static DIMENSION_TYPES_{}: &[(&str, &[u8])] = &[",
            folder.to_uppercase()
        );
        for (reg_name, entries) in load_version(folder) {
            if reg_name != "dimension_type" {
                continue;
            }
            for (entry, element) in entries {
                let bytes = Nbt::from(into_compound(element)).write();
                let _ = write!(out, "({entry:?}, {}),", byte_literal(&bytes));
            }
        }
        let _ = writeln!(out, "];");
    }
    out
}

fn byte_literal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 + 3);
    out.push_str("b\"");
    for &b in bytes {
        let _ = write!(out, "\\x{b:02x}");
    }
    out.push('"');
    out
}

/// Datapack folders whose tags the translator completes.
const TAG_VERSIONS: &[&str] = &[
    "1_19_4", "1_20", "1_20_2", "1_21", "1_21_2", "1_21_4", "1_21_5", "1_21_6", "1_21_7", "1_21_9",
    "1_21_11", "26_1", "26_2", "26_3",
];

/// `(registry, tag)` to its raw values
fn load_tags(folder: &str) -> HashMap<(String, String), Vec<String>> {
    fn walk(dir: &Path, rel: &str, out: &mut HashMap<(String, String), Vec<String>>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let rel = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if path.is_dir() {
                walk(&path, &rel, out);
            } else if let Some(rel) = rel.strip_suffix(".json") {
                // worldgen registries take two segments, e.g. `worldgen/biome`
                let segments = if rel.starts_with("worldgen/") { 2 } else { 1 };
                let mut parts = rel.splitn(segments + 1, '/');
                let registry: Vec<_> = parts.by_ref().take(segments).collect();
                let Some(tag) = parts.next() else { continue };
                let json: Value =
                    serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
                let values = json["values"]
                    .as_array()
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(|v| v.as_str().or_else(|| v["id"].as_str()))
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                out.insert((registry.join("/"), tag.to_string()), values);
            }
        }
    }
    let mut out = HashMap::new();
    walk(
        &datapack_dir(folder).join("data/minecraft/tags"),
        "",
        &mut out,
    );
    out
}

/// Entry names of a tag with nested `#tag` references resolved.
fn resolve_tag(
    tags: &HashMap<(String, String), Vec<String>>,
    registry: &str,
    tag: &str,
    seen: &mut Vec<String>,
    out: &mut Vec<String>,
) {
    if seen.iter().any(|t| t == tag) {
        return;
    }
    seen.push(tag.to_string());
    for value in tags
        .get(&(registry.to_string(), tag.to_string()))
        .into_iter()
        .flatten()
    {
        if let Some(nested) = value.strip_prefix('#') {
            let nested = nested.strip_prefix("minecraft:").unwrap_or(nested);
            resolve_tag(tags, registry, nested, seen, out);
        } else {
            let name = value
                .strip_prefix("minecraft:")
                .unwrap_or(value)
                .to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
}

/// Per version, the tags 26.4 no longer has, with resolved entry names.
fn missing_tag_tables() -> String {
    let current = load_tags(CURRENT);
    assert!(!current.is_empty(), "datapack folder {CURRENT} has no tags");
    let mut out = String::new();
    for folder in TAG_VERSIONS {
        let tags = load_tags(folder);
        let mut missing: Vec<_> = tags
            .keys()
            .filter(|key| !current.contains_key(*key))
            .collect();
        missing.sort();
        let _ = write!(
            out,
            "pub static MISSING_TAGS_{}: &[(&str, &str, &[&str])] = &[",
            folder.to_uppercase()
        );
        for (registry, tag) in missing {
            let mut entries = Vec::new();
            resolve_tag(&tags, registry, tag, &mut Vec::new(), &mut entries);
            let _ = write!(out, "({registry:?}, \"minecraft:{tag}\", &{entries:?}),");
        }
        let _ = writeln!(out, "];");
    }
    out
}

/// Writes the crate's generated files.
pub fn main() {
    if let Err(error) = vanilla::ensure_datapacks(SYNCED_REGISTRIES) {
        panic!(
            "Failed to extract the older versions' data from Mojang's server jars: {error}\n\
             Check the internet connection, or set {} to a directory of <version>.jar server jars. \
             Versions before 1.19.4 run their data generator: Java 17+ via {}, JAVA_HOME or PATH.",
            vanilla::JAR_DIR_ENV,
            vanilla::JAVA_ENV,
        );
    }
    let via = via::Mappings::load();
    write(
        "packet_ids.rs",
        &packet_ids::generate(&format!("{CORE_ASSETS}/packets.json")),
    );
    write(
        "texts.rs",
        &texts::generate(&format!("{CORE_ASSETS}/en_us_java.json")),
    );
    write("registry.rs", &registry_tables());
    write("entity_data.rs", &entity_data_tables());
    write("block_id.rs", &via.block_id_tables());
    write(
        "remap.rs",
        &via.remap_modules(&format!("{CORE_ASSETS}/items.json")),
    );
}

fn write(file: &str, code: &str) {
    fs::create_dir_all(OUT_DIR).unwrap();
    let code = format_code(code).unwrap_or_else(|_| code.to_owned());
    fs::write(
        Path::new(OUT_DIR).join(file),
        format!("/* This file is generated. Do not edit manually. */\n{code}"),
    )
    .unwrap();
}

/// Synced registries, tags, and the codecs older versions got them in.
fn registry_tables() -> String {
    let mut blobs: Vec<Vec<u8>> = Vec::new();
    let mut blob_ids: HashMap<Vec<u8>, usize> = HashMap::new();
    let mut tables = String::new();

    for folder in VERSIONS {
        let _ = writeln!(
            tables,
            "pub static REGISTRIES_{}: &[SyncedRegistry] = &[",
            folder.to_uppercase()
        );
        for (reg_name, entries) in load_version(folder) {
            let _ = write!(tables, "SyncedRegistry {{ id: {reg_name:?}, entries: &[");
            for (entry, element) in entries {
                let bytes = network_nbt(element);
                let next = blobs.len();
                let id = *blob_ids.entry(bytes.clone()).or_insert(next);
                if id == next {
                    blobs.push(bytes);
                }
                let _ = write!(tables, "({entry:?}, B{id}),");
            }
            let _ = writeln!(tables, "] }},");
        }
        let _ = writeln!(tables, "];");
    }

    for folder in NAME_VERSIONS {
        let loaded = load_version(folder);
        assert!(
            !loaded.is_empty(),
            "datapack folder {folder} has no synced registries"
        );
        let _ = write!(
            tables,
            "pub static NAMES_{}: &[(&str, &[&str])] = &[",
            folder.to_uppercase()
        );
        for (reg_name, entries) in loaded {
            let names: Vec<_> = entries.iter().map(|(name, _)| name.as_str()).collect();
            let _ = write!(tables, "({reg_name:?}, &{names:?}),");
        }
        let _ = writeln!(tables, "];");
    }

    let codec = Nbt::from(registry_codec(CODEC_VERSION)).write_unnamed();

    let mut out = String::new();
    for (id, blob) in blobs.iter().enumerate() {
        let _ = writeln!(out, "static B{id}: &[u8] = {};", byte_literal(blob));
    }
    out.push_str(&tables);
    out.push_str(&missing_tag_tables());
    out.push_str(&login_tables());
    let _ = writeln!(
        out,
        "pub static CODEC_{}: &[u8] = {};",
        CODEC_VERSION.to_uppercase(),
        byte_literal(&codec)
    );

    out
}
