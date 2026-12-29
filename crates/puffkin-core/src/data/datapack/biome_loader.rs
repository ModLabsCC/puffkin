//! The biomes of data packs, together with the features and carvers that they use.
//!
//! Reads them like vanilla's `Biome.DIRECT_CODEC`. Clients get the whole file and leave if they
//! can't read it. So this also checks the colours, music and sounds, which only they use.

use std::collections::HashMap;
use std::slice;

use puffkin_data::added_feature::{CONFIGURED, PLACED};
use puffkin_data::biome::{Biome, SpawnCosts, SpawnGroups, Spawner};
use puffkin_data::carver::CarverConfig;
use puffkin_data::configured_feature::ConfiguredFeature as ConfiguredFeatureId;
use puffkin_data::custom_biome::{self, MAX_BIOMES};
use puffkin_data::entity::{EntityType, MobCategory};
use puffkin_data::environment_attribute::{EnvironmentAttribute, EnvironmentAttributeType};
use puffkin_data::placed_feature::PlacedFeature as PlacedFeatureId;
use puffkin_data::registry::RegistryEntryData;
use puffkin_data::sound::Sound;
use puffkin_util::biome::{TemperatureModifier, Weather};
use puffkin_util::math::int_provider::{IntProvider, NormalIntProvider};
use puffkin_world::generation::feature::configured_features::{
    CONFIGURED_FEATURES, ConfiguredFeature,
};
use puffkin_world::generation::feature::placed_features::{
    PLACED_FEATURES, PlacedFeature, PlacedFeatureWrapper,
};
use puffkin_world::generation::feature::reader::value::{
    Fields, Read, any_int, boolean, double, float, int, int_provider, list, one_or_more, string,
    strip_namespace, unknown, within,
};
use puffkin_world::generation::feature::reader::{FeatureReader, carver};
use serde_json::Value;
use tracing::error;

use super::dynamic_registry_loader::{
    Definitions, for_clients, json_to_registry_nbt_bytes, merge_dynamic_registry_entries,
};
use super::dynamic_registry_manager::{DynamicRegistry, RegisterEntryError};
use super::tag_loader::full_id;

pub(super) const REGISTRY: &str = "minecraft:worldgen/biome";
pub(super) const FEATURE_REGISTRY: &str = "minecraft:worldgen/feature";
pub(super) const PLACED_FEATURE_REGISTRY: &str = "minecraft:worldgen/placed_feature";
pub(super) const BLOCK_STATE_PROVIDER_REGISTRY: &str = "minecraft:worldgen/block_state_provider";
pub(super) const CARVER_REGISTRY: &str = "minecraft:worldgen/carver";

/// `AttributeRange.UNIT_FLOAT_EPSILON`: with 1, a chunk would never have enough animals.
const MAX_CREATURE_PROBABILITY: f32 = 0.999_999_9;
/// The default of `EnvironmentAttributes.CREATURE_WORLD_GEN_SPAWN_PROBABILITY`.
const DEFAULT_CREATURE_PROBABILITY: f32 = 0.1;
/// What Bedrock players see in place of a biome that they don't have: plains.
const BEDROCK_FALLBACK_ID: u8 = Biome::PLAINS.be_network_id;

/// What data packs bring for the generation of worlds, by full name.
#[derive(Default)]
pub(super) struct WorldgenDefinitions {
    biomes: HashMap<String, Value>,
    features: HashMap<String, Value>,
    placed_features: HashMap<String, Value>,
    block_state_providers: HashMap<String, Value>,
    carvers: HashMap<String, Value>,
}

impl WorldgenDefinitions {
    pub(super) fn take(definitions: &mut Definitions) -> Self {
        Self {
            biomes: definitions.take(REGISTRY),
            features: definitions.take(FEATURE_REGISTRY),
            placed_features: definitions.take(PLACED_FEATURE_REGISTRY),
            block_state_providers: definitions.take(BLOCK_STATE_PROVIDER_REGISTRY),
            carvers: definitions.take(CARVER_REGISTRY),
        }
    }

    #[cfg(test)]
    pub(super) fn of_biomes(biomes: HashMap<String, Value>) -> Self {
        Self {
            biomes,
            ..Self::default()
        }
    }
}

/// The content of [`WorldgenDefinitions`], ready to use.
pub(super) struct Worldgen {
    registry: DynamicRegistry,
    biomes: Vec<Biome>,
    features: HashMap<ConfiguredFeatureId, ConfiguredFeature>,
    placed_features: HashMap<PlacedFeatureId, PlacedFeature>,
}

impl Worldgen {
    /// Reads `definitions`. The registry is the `vanilla` one with their biomes on top, except
    /// for those that can't be read.
    pub(super) fn read(
        vanilla: &DynamicRegistry,
        mut definitions: WorldgenDefinitions,
    ) -> Result<Self, RegisterEntryError> {
        // Features and biomes can name each other, so all names have to be known first.
        for name in definitions.features.keys() {
            if ConfiguredFeatureId::from_name(name).is_none() {
                CONFIGURED.add(name);
            }
        }
        for name in definitions.placed_features.keys() {
            if PlacedFeatureId::from_name(name).is_none() {
                PLACED.add(name);
            }
        }
        let carvers = read_all("carver", &definitions.carvers, |name, definition| {
            Ok((name.to_owned(), &*Box::leak(Box::new(carver(definition)?))))
        });

        loop {
            let registry = with_definitions(vanilla, &definitions.biomes);
            if registry.len() > MAX_BIOMES {
                return Err(RegisterEntryError::RawIdLimit);
            }
            let ids = ids_of_added(&registry);
            let mut reader = BiomeReader {
                features: FeatureReader::new(&definitions.block_state_providers, &ids),
                carvers: &carvers,
                unnamed_features: HashMap::new(),
            };
            let mut biomes = Vec::with_capacity(definitions.biomes.len());
            let mut refused = Vec::new();
            for (name, definition) in &definitions.biomes {
                let id = registry
                    .get_raw_id(name)
                    .and_then(|id| u8::try_from(id).ok())
                    .ok_or(RegisterEntryError::RawIdLimit)?;
                match reader.biome(id, name, definition) {
                    Ok(biome) => biomes.push(biome),
                    Err(reason) => {
                        error!("Couldn't load biome {name}: {reason}");
                        refused.push(name.clone());
                    }
                }
            }
            if refused.is_empty() {
                let mut placed_features = reader.unnamed_features;
                placed_features.extend(read_all(
                    "placed feature",
                    &definitions.placed_features,
                    |name, definition| {
                        let id = PlacedFeatureId::from_name(name).ok_or("there are too many")?;
                        Ok((id, reader.features.placed_feature(definition)?))
                    },
                ));
                let features = read_all("feature", &definitions.features, |name, definition| {
                    let id = ConfiguredFeatureId::from_name(name).ok_or("there are too many")?;
                    Ok((id, reader.features.configured_feature(definition)?))
                });
                return Ok(Self {
                    registry,
                    biomes,
                    features,
                    placed_features,
                });
            }
            // The ids after a refused biome move up.
            for name in refused {
                definitions.biomes.remove(&name);
            }
        }
    }

    /// Replaces what was loaded before, and returns the registry of biomes.
    pub(super) fn install(self) -> DynamicRegistry {
        PLACED_FEATURES.load(self.placed_features);
        CONFIGURED_FEATURES.load(self.features);
        custom_biome::load(self.biomes);
        self.registry
    }
}

/// Reads one more biome, whose features have to be registered already.
pub(super) fn read(
    id: u8,
    name: &str,
    definition: &Value,
    registry: &DynamicRegistry,
) -> Read<Biome> {
    let ids = ids_of_added(registry);
    let (providers, carvers) = (HashMap::new(), HashMap::new());
    let mut reader = BiomeReader {
        features: FeatureReader::new(&providers, &ids),
        carvers: &carvers,
        unnamed_features: HashMap::new(),
    };
    let biome = reader.biome(id, name, definition)?;
    if reader.unnamed_features.is_empty() {
        Ok(biome)
    } else {
        Err("its features need files of their own in a data pack".into())
    }
}

/// A biome that the server only knows the name of. Nothing spawns or grows in it.
pub(super) fn without_content(id: u8, name: &str) -> Biome {
    Biome {
        id,
        registry_id: name.to_owned().leak(),
        be_network_id: BEDROCK_FALLBACK_ID,
        boolean_attributes: &[],
        weather: Biome::PLAINS.weather,
        carvers: &[],
        features: &[],
        creature_spawn_probability: DEFAULT_CREATURE_PROBABILITY,
        spawners: NO_SPAWNERS,
        spawn_costs: &[],
    }
}

const NO_SPAWNERS: SpawnGroups = SpawnGroups {
    monster: &[],
    ambient: &[],
    axolotls: &[],
    creature: &[],
    misc: &[],
    underground_water_creature: &[],
    water_ambient: &[],
    water_creature: &[],
};

fn with_definitions(vanilla: &DynamicRegistry, biomes: &HashMap<String, Value>) -> DynamicRegistry {
    let entries: HashMap<_, _> = biomes
        .iter()
        .map(|(name, definition)| {
            let entry = RegistryEntryData {
                entry_id: name.clone(),
                data: Some(for_clients(json_to_registry_nbt_bytes(definition))),
            };
            (name.clone(), entry)
        })
        .collect();
    let entries = merge_dynamic_registry_entries(&vanilla.entries, &entries);
    DynamicRegistry::new(REGISTRY.to_owned(), entries)
}

fn ids_of_added(registry: &DynamicRegistry) -> HashMap<String, u8> {
    (0..=u8::MAX)
        .zip(&registry.entries)
        .filter(|(id, _)| Biome::built_in(*id).is_none())
        .map(|(id, entry)| (entry.entry_id.clone(), id))
        .collect()
}

/// Reads all `definitions` and logs those that aren't valid. Vanilla refuses to start then.
fn read_all<K: Eq + std::hash::Hash, T>(
    kind: &str,
    definitions: &HashMap<String, Value>,
    read: impl Fn(&str, &Value) -> Read<(K, T)>,
) -> HashMap<K, T> {
    let read = definitions
        .iter()
        .filter_map(|(name, definition)| match read(name, definition) {
            Ok(entry) => Some(entry),
            Err(reason) => {
                error!("Couldn't load {kind} {name}: {reason}");
                None
            }
        });
    read.collect()
}

struct BiomeReader<'a> {
    features: FeatureReader<'a>,
    carvers: &'a HashMap<String, &'static CarverConfig>,
    /// The features that are written into biomes.
    unnamed_features: HashMap<PlacedFeatureId, PlacedFeature>,
}

impl BiomeReader<'_> {
    fn biome(&mut self, id: u8, name: &str, definition: &Value) -> Read<Biome> {
        let fields = Fields::of(definition)?;
        let any_float = float(f32::MIN..=f32::MAX);
        let weather = Weather::new(
            fields.required("has_precipitation", boolean)?,
            fields.required("temperature", &any_float)?,
            fields.or("temperature_modifier", TemperatureModifier::None, |value| {
                Ok(match string(value)? {
                    "none" => TemperatureModifier::None,
                    "frozen" => TemperatureModifier::Frozen,
                    other => return unknown("modifier", other),
                })
            })?,
            fields.required("downfall", &any_float)?,
        );
        fields.required("effects", check_effects)?;
        let attributes = fields
            .optional("attributes", Attributes::read)?
            .unwrap_or_default();
        let spawns = attributes.spawns.unwrap_or(Spawns {
            spawners: NO_SPAWNERS,
            costs: &[],
        });
        let built_in = Biome::built_in(id);

        Ok(Biome {
            id,
            registry_id: built_in
                .map_or_else(|| &*name.to_owned().leak(), |biome| biome.registry_id),
            be_network_id: built_in.map_or(BEDROCK_FALLBACK_ID, |biome| biome.be_network_id),
            boolean_attributes: attributes.booleans.leak(),
            weather,
            carvers: fields
                .required("carvers", |value| {
                    Ok(readable_entries(name, "carver", value, |value| {
                        self.carver(value)
                    }))
                })?
                .leak(),
            features: fields
                .required("features", |value| {
                    let steps = value.as_array().ok_or("expected a list")?.iter();
                    let features = steps.map(|step| &*self.features_of_step(name, step).leak());
                    Ok(features.collect::<Vec<_>>())
                })?
                .leak(),
            creature_spawn_probability: attributes
                .creature_probability
                .unwrap_or(DEFAULT_CREATURE_PROBABILITY),
            spawners: spawns.spawners,
            spawn_costs: spawns.costs,
        })
    }

    fn carver(&self, value: &Value) -> Read<&'static CarverConfig> {
        let Some(name) = value.as_str() else {
            return Ok(&*Box::leak(Box::new(carver(value)?)));
        };
        self.carvers
            .get(&full_id(name))
            .copied()
            .or_else(|| CarverConfig::built_in(strip_namespace(name)))
            .map_or_else(|| unknown("carver", name), Ok)
    }

    fn features_of_step(&mut self, biome: &str, step: &Value) -> Vec<PlacedFeatureId> {
        let mut features = Vec::new();
        for reference in readable_entries(biome, "feature", step, |value| {
            self.features.placed_feature_reference(value)
        }) {
            let id = match reference {
                PlacedFeatureWrapper::Named(id) => id,
                PlacedFeatureWrapper::Direct(feature) => {
                    let Some(id) = PLACED.add_unnamed().map(PlacedFeatureId::Added) else {
                        error!("Biome {biome}: feature: there are too many");
                        continue;
                    };
                    self.unnamed_features.insert(id, feature);
                    id
                }
            };
            // Vanilla's `FeatureSorter` would find a cycle.
            if features.contains(&id) {
                error!("Biome {biome}: feature: {} is there twice", id.to_name());
            } else {
                features.push(id);
            }
        }
        features
    }
}

/// The entries of a list, or the only one. Vanilla logs carvers and features that it can't read
/// and goes on without them.
fn readable_entries<T>(
    biome: &str,
    kind: &str,
    value: &Value,
    read: impl Fn(&Value) -> Read<T>,
) -> Vec<T> {
    let entries = value
        .as_array()
        .map_or(slice::from_ref(value), Vec::as_slice);
    let entries = entries.iter().filter_map(|entry| match read(entry) {
        Ok(entry) => Some(entry),
        Err(reason) => {
            error!("Biome {biome}: {kind}: {reason}");
            None
        }
    });
    entries.collect()
}

/// `BiomeSpecialEffects.CODEC`, which only clients use.
fn check_effects(value: &Value) -> Read<()> {
    let fields = Fields::of(value)?;
    fields.required("water_color", |value| check_color(value, 6))?;
    for name in ["foliage_color", "dry_foliage_color", "grass_color"] {
        fields.optional(name, |value| check_color(value, 6))?;
    }
    fields.optional("grass_color_modifier", |value| match string(value)? {
        "none" | "dark_forest" | "swamp" => Ok(()),
        other => unknown("modifier", other),
    })?;
    Ok(())
}

/// `ExtraCodecs.STRING_RGB_COLOR` with 6 digits, `STRING_ARGB_COLOR` with 8.
fn check_color(value: &Value, digits: usize) -> Read<()> {
    let is_valid = match value {
        Value::String(color) => color.strip_prefix('#').is_some_and(|color| {
            color.len() == digits && color.bytes().all(|digit| digit.is_ascii_hexdigit())
        }),
        Value::Array(parts) => parts.len() == digits / 2 && parts.iter().all(Value::is_number),
        number => number.is_i64(),
    };
    if is_valid {
        Ok(())
    } else {
        Err(format!("{value} is not a color"))
    }
}

struct Spawns {
    spawners: SpawnGroups,
    costs: &'static [(&'static str, SpawnCosts)],
}

/// The attributes that the server itself uses.
#[derive(Default)]
struct Attributes {
    booleans: Vec<(EnvironmentAttribute, bool)>,
    creature_probability: Option<f32>,
    spawns: Option<Spawns>,
}

impl Attributes {
    /// `EnvironmentAttributeMap.CODEC_ONLY_POSITIONAL`.
    fn read(value: &Value) -> Read<Self> {
        let mut attributes = Self::default();
        for (name, value) in Fields::of(value)?.iter() {
            let Some(attribute) = EnvironmentAttribute::from_name(name) else {
                return unknown("attribute", name);
            };
            if !attribute.is_positional() {
                return Err(format!("{name} can't be different in a biome"));
            }
            attributes
                .read_entry(attribute, value)
                .map_err(within(name))?;
        }
        Ok(attributes)
    }

    fn read_entry(&mut self, attribute: EnvironmentAttribute, entry: &Value) -> Read<()> {
        let (modifier, value) = match entry.get("modifier") {
            Some(modifier) => (
                Some(string(modifier)?),
                entry.get("argument").ok_or("argument is missing")?,
            ),
            None => (None, entry),
        };
        let overrides = matches!(modifier, None | Some("override"));
        match attribute.attribute_type() {
            EnvironmentAttributeType::Boolean => {
                let value = boolean(value)?;
                if overrides {
                    self.booleans.push((attribute, value));
                } else if !attribute.is_syncable() {
                    return Err("only the modifier override works yet".into());
                }
            }
            EnvironmentAttributeType::MobSpawnSettings => {
                if !overrides && modifier != Some("overlay") {
                    return Err("only the modifiers override and overlay work".into());
                }
                self.spawns = Some(spawns(value)?);
            }
            EnvironmentAttributeType::Float
                if attribute == EnvironmentAttribute::GameplayCreatureWorldGenSpawnProbability =>
            {
                if !overrides {
                    return Err("only the modifier override works yet".into());
                }
                let probability = float(0.0..=MAX_CREATURE_PROBABILITY)(value)?;
                self.creature_probability = Some(probability);
            }
            EnvironmentAttributeType::Float if overrides => {
                float(f32::MIN..=f32::MAX)(value)?;
            }
            EnvironmentAttributeType::RgbColor if overrides => check_color(value, 6)?,
            EnvironmentAttributeType::ArgbColor if overrides => check_color(value, 8)?,
            EnvironmentAttributeType::BackgroundMusic => check_background_music(value)?,
            EnvironmentAttributeType::AmbientSounds => check_ambient_sounds(value)?,
            _ => {}
        }
        Ok(())
    }
}

/// `MobSpawnSettings.CODEC`.
fn spawns(value: &Value) -> Read<Spawns> {
    let fields = Fields::of(value)?;
    let mut spawners = NO_SPAWNERS;
    for (category, value) in fields.required("spawns_by_category", Fields::of)?.iter() {
        let group = match category.as_str() {
            "monster" => &mut spawners.monster,
            "creature" => &mut spawners.creature,
            "ambient" => &mut spawners.ambient,
            "axolotls" => &mut spawners.axolotls,
            "underground_water_creature" => &mut spawners.underground_water_creature,
            "water_creature" => &mut spawners.water_creature,
            "water_ambient" => &mut spawners.water_ambient,
            "misc" => &mut spawners.misc,
            other => return unknown("mob category", other),
        };
        *group = list(value, spawner)
            .map_err(within(category))
            .map_err(within("spawns_by_category"))?
            .leak();
    }

    let costs = fields.required("spawn_costs", Fields::of)?;
    let costs: Read<Vec<_>> = costs
        .iter()
        .map(|(name, value)| {
            let fields = Fields::of(value).map_err(within(name))?;
            let number = |field| {
                fields
                    .required(field, double(f64::MIN..=f64::MAX))
                    .map_err(within(name))
            };
            let costs = SpawnCosts {
                energy_budget: number("energy_budget")?,
                charge: number("charge")?,
            };
            Ok((entity_type(name)?.resource_name, costs))
        })
        .collect();
    Ok(Spawns {
        spawners,
        costs: costs.map_err(within("spawn_costs"))?.leak(),
    })
}

fn spawner(value: &Value) -> Read<Spawner> {
    let fields = Fields::of(value)?;
    let mut entity_type = fields.required("type", |name| entity_type(string(name)?))?;
    // As in the constructor of `SpawnerData`.
    if entity_type.category == &MobCategory::MISC {
        entity_type = &EntityType::PIG;
    }
    let (min_count, max_count) = fields.required("count", |count| {
        Ok(match int_provider(i32::MIN..=i32::MAX)(count)? {
            IntProvider::Constant(count) => (count, count),
            IntProvider::Object(NormalIntProvider::Constant(count)) => (count.value, count.value),
            IntProvider::Object(NormalIntProvider::Uniform(count)) => {
                (count.min_inclusive, count.max_inclusive)
            }
            IntProvider::Object(_) => return Err("only constant and uniform work yet".into()),
        })
    })?;
    Ok(Spawner {
        r#type: format!("minecraft:{}", entity_type.resource_name).leak(),
        min_count,
        max_count,
        weight: fields.required("weight", int(0..=i32::MAX))?,
    })
}

fn entity_type(name: &str) -> Read<&'static EntityType> {
    EntityType::from_name(strip_namespace(name)).map_or_else(|| unknown("entity type", name), Ok)
}

/// `BackgroundMusic.CODEC`.
fn check_background_music(value: &Value) -> Read<()> {
    let fields = Fields::of(value)?;
    for situation in ["default", "creative", "underwater"] {
        fields.optional(situation, |music| {
            let fields = Fields::of(music)?;
            fields.required("sound", check_sound)?;
            fields.required("min_delay", int(0..=i32::MAX))?;
            fields.required("max_delay", int(0..=i32::MAX))?;
            fields.optional("replace_current_music", boolean)
        })?;
    }
    Ok(())
}

/// `AmbientSounds.CODEC`.
fn check_ambient_sounds(value: &Value) -> Read<()> {
    let any_double = double(f64::MIN..=f64::MAX);
    let fields = Fields::of(value)?;
    fields.optional("loop", check_sound)?;
    fields.optional("mood", |mood| {
        let fields = Fields::of(mood)?;
        fields.required("sound", check_sound)?;
        fields.required("tick_delay", any_int)?;
        fields.required("block_search_extent", any_int)?;
        fields.required("offset", &any_double)
    })?;
    fields.optional("additions", |additions| {
        one_or_more(additions, |addition| {
            let fields = Fields::of(addition)?;
            fields.required("sound", check_sound)?;
            fields.required("tick_chance", &any_double)
        })
    })?;
    Ok(())
}

/// `SoundEvent.CODEC`. A sound of a resource pack has no name for the server, so it has to be
/// written as `{"sound_id": "namespace:sound"}`.
fn check_sound(value: &Value) -> Read<()> {
    let Some(name) = value.as_str() else {
        return Fields::of(value)?.required("sound_id", string).map(|_| ());
    };
    if Sound::from_name(strip_namespace(name)).is_some() {
        Ok(())
    } else {
        Err(format!(
            "unknown sound {name}. Those of resource packs are written as {{\"sound_id\": \"{name}\"}}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use puffkin_data::Block;
    use puffkin_data::packet::CURRENT_MC_VERSION;
    use puffkin_nbt::deserializer::{NbtReadHelperJava, NbtStreamReader};
    use puffkin_nbt::{Nbt, NbtCompound};
    use puffkin_world::generation::block_state_provider::BlockStateProvider;
    use puffkin_world::generation::feature::configured_features::ConfiguredFeature;
    use puffkin_world::generation::feature::placed_features::Feature;
    use serde_json::json;

    use super::super::dynamic_registry_manager::DynamicRegistryManager;
    use super::*;

    fn vanilla_registry() -> DynamicRegistry {
        let entries =
            DynamicRegistryManager::new(CURRENT_MC_VERSION).get_registry_entries(REGISTRY);
        DynamicRegistry::new(REGISTRY.to_owned(), entries)
    }

    fn definitions(entries: &[(&str, Value)]) -> HashMap<String, Value> {
        let entries = entries.iter().cloned();
        entries
            .map(|(name, definition)| (name.to_owned(), definition))
            .collect()
    }

    fn read(definitions: WorldgenDefinitions) -> Worldgen {
        let Ok(worldgen) = Worldgen::read(&vanilla_registry(), definitions) else {
            panic!("too many biomes");
        };
        worldgen
    }

    /// A biome with only what vanilla requires, and `attributes`.
    fn biome_with(attributes: &Value) -> Value {
        json!({
            "has_precipitation": false,
            "temperature": 2,
            "downfall": 0.0,
            "effects": {"water_color": "#3f76e4"},
            "attributes": attributes,
            "carvers": [],
            "features": []
        })
    }

    /// The build turns the same files into code, separately from the loader.
    #[test]
    fn vanilla_biomes_read_like_the_built_in_ones() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/datapack/data/minecraft/worldgen/biome");
        let mut biomes = HashMap::new();
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let name = path.file_stem().unwrap().to_str().unwrap();
            let definition = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            biomes.insert(format!("minecraft:{name}"), definition);
        }
        let count = biomes.len();

        let worldgen = read(WorldgenDefinitions {
            biomes,
            ..Default::default()
        });

        assert_eq!(worldgen.biomes.len(), count);
        assert_eq!(worldgen.registry.len(), vanilla_registry().len());
        for biome in worldgen.biomes {
            let mut built_in = format!("{:?}", Biome::built_in(biome.id).unwrap());
            let mut ours = format!("{biome:?}");
            // The order of these has no meaning, and the build sorts them.
            for text in [&mut built_in, &mut ours] {
                let mut parts: Vec<_> = text.split("), (").collect();
                parts.sort_unstable();
                *text = parts.join("), (");
            }
            assert_eq!(ours, built_in);
        }
    }

    #[test]
    fn biomes_of_packs_have_mobs_features_and_carvers() {
        let spawns = json!({
            "spawns_by_category": {
                "monster": [
                    {"type": "zombie", "count": {"type": "uniform", "min_inclusive": 2, "max_inclusive": 5}, "weight": 7},
                    // Vanilla spawns a pig in place of everything that isn't a mob.
                    {"type": "minecraft:arrow", "count": 1, "weight": 1}
                ]
            },
            "spawn_costs": {"minecraft:zombie": {"energy_budget": 0.12, "charge": 1}}
        });
        let mut biome = biome_with(&json!({
            "minecraft:gameplay/natural_mob_spawns": {"modifier": "overlay", "argument": spawns},
            "minecraft:gameplay/creature_world_gen_spawn_probability": 0.25,
            "minecraft:gameplay/water_evaporates": true
        }));
        biome["temperature_modifier"] = "frozen".into();
        biome["carvers"] = json!(["minecraft:canyon", "test:hole", "test:missing"]);
        biome["features"] = json!([
            [],
            "test:gems",
            ["minecraft:ore_dirt", {"feature": "test:gem", "placement": []}]
        ]);
        let feature = json!({
            "type": "minecraft:simple_block",
            "to_place": {"type": "minecraft:simple", "state": {"id": "minecraft:emerald_block"}}
        });
        let placed_feature = json!({
            "feature": "test:gem",
            "placement": [{"type": "minecraft:count", "count": 3}]
        });
        let carver = json!({
            "type": "cave",
            "probability": 0.5,
            "y": {"type": "uniform", "min_inclusive": {"above_bottom": 8}, "max_inclusive": {"absolute": 180}},
            "count": 4,
            "thickness": 2.0,
            "room_vertical_radius_multiplier": 1.0,
            "horizontal_radius_multiplier": 1.0,
            "vertical_radius_multiplier": 1.0,
            "floor_level": -0.7
        });

        let worldgen = read(WorldgenDefinitions {
            biomes: definitions(&[("test:quarry", biome)]),
            features: definitions(&[("test:gem", feature)]),
            placed_features: definitions(&[("test:gems", placed_feature)]),
            carvers: definitions(&[("test:hole", carver)]),
            ..Default::default()
        });

        let [biome] = &worldgen.biomes[..] else {
            panic!("the biome was refused");
        };
        assert_eq!(biome.registry_id, "test:quarry");
        assert_eq!(
            Some(u32::from(biome.id)),
            worldgen.registry.get_raw_id("test:quarry")
        );
        let monsters: Vec<_> = biome
            .spawners
            .monster
            .iter()
            .map(|entry| (entry.r#type, entry.min_count, entry.max_count, entry.weight))
            .collect();
        assert_eq!(
            monsters,
            [("minecraft:zombie", 2, 5, 7), ("minecraft:pig", 1, 1, 1)]
        );
        assert!(biome.spawners.creature.is_empty());
        let [("zombie", costs)] = biome.spawn_costs else {
            panic!("wrong costs: {:?}", biome.spawn_costs);
        };
        assert_eq!((costs.energy_budget, costs.charge), (0.12, 1.0));
        assert!((biome.creature_spawn_probability - 0.25).abs() < f32::EPSILON);
        assert_eq!(
            biome.boolean_attributes,
            [(EnvironmentAttribute::GameplayWaterEvaporates, true)]
        );
        let weather = Weather::new(false, 2.0, TemperatureModifier::Frozen, 0.0);
        assert_eq!(format!("{:?}", biome.weather), format!("{weather:?}"));

        // The unknown carver is left out.
        let probabilities: Vec<_> = biome
            .carvers
            .iter()
            .map(|carver| carver.probability)
            .collect();
        assert_eq!(probabilities, [0.01, 0.5]);

        let [[], [gems], [dirt, unnamed]] = biome.features else {
            panic!("wrong features: {:?}", biome.features);
        };
        assert_eq!(gems.to_name(), "test:gems");
        assert_eq!(*dirt, PlacedFeatureId::OreDirt);
        assert_eq!(worldgen.placed_features[gems].placement.len(), 1);
        assert!(worldgen.placed_features[unnamed].placement.is_empty());
        let Feature::Named(gem) = &worldgen.placed_features[gems].feature else {
            panic!("the feature lost its name");
        };
        let ConfiguredFeature::SimpleBlock(gem) = &worldgen.features[gem] else {
            panic!("wrong type of feature");
        };
        let BlockStateProvider::Simple(provider) = &gem.to_place else {
            panic!("wrong type of provider");
        };
        assert_eq!(provider.state.id, Block::EMERALD_BLOCK.default_state.id);
    }

    #[test]
    fn music_and_sounds_reach_the_clients() {
        let music = json!({
            "default": {
                "sound": {"sound_id": "test:music.quarry"},
                "min_delay": 100,
                "max_delay": 200
            }
        });
        let sounds = json!({
            "loop": "minecraft:ambient.cave",
            "mood": {
                "sound": "ambient.cave",
                "tick_delay": 6000,
                "block_search_extent": 8,
                "offset": 2.0
            },
            "additions": {"sound": "minecraft:ambient.cave", "tick_chance": 0.01}
        });
        let biome = biome_with(&json!({
            "minecraft:audio/background_music": music,
            "minecraft:audio/ambient_sounds": sounds
        }));

        let worldgen = read(WorldgenDefinitions {
            biomes: definitions(&[("test:quarry", biome.clone())]),
            ..Default::default()
        });

        let id = worldgen.registry.get_raw_id("test:quarry").unwrap();
        let sent = worldgen.registry.entries[id as usize].data.as_deref();
        assert_eq!(nbt(sent.unwrap()), nbt(&json_to_registry_nbt_bytes(&biome)));
    }

    fn nbt(data: &[u8]) -> NbtCompound {
        let mut cursor = std::io::Cursor::new(data);
        let mut reader = NbtReadHelperJava::new(NbtStreamReader(&mut cursor));
        Nbt::read_unnamed(&mut reader).unwrap().root_tag
    }

    /// Clients leave when they can't read an entry of a registry.
    #[test]
    fn biomes_that_clients_could_not_read_are_left_out() {
        let mut without_water = biome_with(&json!({}));
        without_water["effects"] = json!({});
        let mut wrong_color = biome_with(&json!({}));
        wrong_color["effects"]["grass_color"] = "green".into();
        let unknown_sound = json!({"sound": "test:quarry", "min_delay": 0, "max_delay": 0});

        let worldgen = read(WorldgenDefinitions {
            biomes: definitions(&[
                ("test:a", without_water),
                ("test:b", wrong_color),
                (
                    "test:c",
                    biome_with(&json!({"minecraft:gameplay/unknown": true})),
                ),
                // Only whole dimensions can have these.
                (
                    "test:d",
                    biome_with(&json!({"minecraft:gameplay/sky_light_level": 3.0})),
                ),
                (
                    "test:e",
                    biome_with(&json!({"audio/background_music": {"default": unknown_sound}})),
                ),
                ("test:f", biome_with(&json!({}))),
                // Vanilla's one stays in place then.
                ("minecraft:plains", json!({"temperature": 1})),
            ]),
            ..Default::default()
        });

        let vanilla = vanilla_registry();
        let names: Vec<_> = worldgen
            .biomes
            .iter()
            .map(|biome| biome.registry_id)
            .collect();
        assert_eq!(names, ["test:f"]);
        assert_eq!(usize::from(worldgen.biomes[0].id), vanilla.len());
        assert_eq!(worldgen.registry.len(), vanilla.len() + 1);
        let plains = usize::from(Biome::PLAINS.id);
        assert_eq!(
            worldgen.registry.entries[plains].data,
            vanilla.entries[plains].data
        );
    }
}
