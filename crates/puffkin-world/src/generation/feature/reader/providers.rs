//! Block states, conditions and heights of features.

use std::num::NonZero;

use puffkin_data::biome::Biome;
use puffkin_data::fluid::Fluid;
use puffkin_data::loaded_tags::HolderSet;
use puffkin_data::tag::RegistryKey;
use puffkin_data::{BlockDirection, PropertyKey};
use puffkin_util::DoublePerlinNoiseParametersCodec;
use puffkin_util::y_offset::YOffset;
use serde_json::Value;

use super::FeatureReader;
use super::value::{
    Fields, Read, any_int, block, block_state, block_states, block_tag, blocks, double, float,
    holder_set, int, int_provider, list, offset, parsed, probability, string, unknown,
    weighted_list, within,
};
use crate::block::BlockStateCodec;
use crate::generation::block_predicate::{
    AllOfBlockPredicate, AnyOfBlockPredicate, BelowHeightmapBlockPredicate, BlockPredicate,
    HasSturdyFacePredicate, HeightRangeBlockPredicate, InsideWorldBoundsBlockPredicate,
    MatchingBiomesBlockPredicate, MatchingBlockTagPredicate, MatchingBlocksBlockPredicate,
    MatchingFluidsBlockPredicate, NotBlockPredicate, OffsetBlocksBlockPredicate,
    ReplaceableBlockPredicate, SolidBlockPredicate, UnobstructedBlockPredicate,
    VolumeMatchBlockPredicate, WouldSurviveBlockPredicate,
};
use crate::generation::block_state_provider::{
    BlockStateProvider, BlockStateRule, CopyPropertiesProvider, DualNoiseBlockStateProvider,
    NoiseBlockStateProvider, NoiseBlockStateProviderBase, NoiseThresholdBlockStateProvider,
    RandomBlockStateProvider, RandomizedIntBlockStateProvider, RotatedBlockStateProvider,
    RuleBasedBlockStateProvider, SimpleStateProvider, WeightedBlockStateProvider,
};
use crate::generation::feature::configured_features::built_in_block_state_provider;
use crate::generation::height_provider::{
    BiasedToBottomHeightProvider, HeightProvider, TrapezoidHeightProvider, UniformHeightProvider,
    VeryBiasedToBottomHeightProvider,
};
use crate::generation::rule::{
    RuleTest, block_match::BlockMatchRuleTest, block_state_match::BlockStateMatchRuleTest,
    random_block_match::RandomBlockMatchRuleTest,
    random_block_state_match::RandomBlockStateMatchRuleTest, tag_match::TagMatchRuleTest,
};

impl FeatureReader<'_> {
    /// Vanilla's `BlockStateProvider.CODEC`: a name from the registry, a block state or a provider
    /// with its type.
    pub(super) fn block_state_provider(&self, value: &Value) -> Read<BlockStateProvider> {
        if let Some(name) = value.as_str() {
            return self.named_block_state_provider(name);
        }
        let fields = Fields::of(value)?;
        if !fields.has("type") {
            return Ok(BlockStateProvider::Simple(SimpleStateProvider {
                state: block_state(value)?,
            }));
        }
        let provider = |name| {
            fields
                .required(name, |value| self.block_state_provider(value))
                .map(Box::new)
        };
        Ok(match fields.kind("type")? {
            "simple" => BlockStateProvider::Simple(SimpleStateProvider {
                state: fields.required("state", block_state)?,
            }),
            "weighted" => BlockStateProvider::Weighted(WeightedBlockStateProvider {
                entries: fields.required("entries", |value| weighted_list(value, block_state))?,
            }),
            "noise" => BlockStateProvider::NoiseProvider(noise_provider(fields)?),
            "dual_noise" => BlockStateProvider::DualNoise(DualNoiseBlockStateProvider {
                base: noise_provider(fields)?,
                variety: fields.required("variety", variety)?,
                slow_noise: fields.required("slow_noise", noise)?,
                slow_scale: fields.required("slow_scale", double(f64::MIN_POSITIVE..=f64::MAX))?,
            }),
            "noise_threshold" => {
                BlockStateProvider::NoiseThreshold(NoiseThresholdBlockStateProvider {
                    base: noise_base(fields)?,
                    threshold: fields.required("threshold", float(-1.0..=1.0))?,
                    high_chance: fields.required("high_chance", probability)?,
                    default_state: fields.required("default_state", block_state)?,
                    low_states: fields.required("low_states", block_states)?,
                    high_states: fields.required("high_states", block_states)?,
                })
            }
            "rotated" => BlockStateProvider::Rotated(RotatedBlockStateProvider {
                state: provider("state")?,
                direction: fields.optional("direction", parsed)?,
            }),
            "random_block" => BlockStateProvider::RandomBlock(RandomBlockStateProvider {
                blocks: fields.required("blocks", blocks)?,
            }),
            "randomized_int" => {
                BlockStateProvider::RandomizedInt(RandomizedIntBlockStateProvider {
                    source: provider("source")?,
                    property: fields.required("property", |value| {
                        let name = string(value)?;
                        PropertyKey::from_str(name).map_or_else(|| unknown("property", name), Ok)
                    })?,
                    values: fields.required("values", int_provider(i32::MIN..=i32::MAX))?,
                })
            }
            "rule_based" => BlockStateProvider::Rule(RuleBasedBlockStateProvider {
                fallback: if fields.has("fallback") {
                    Some(provider("fallback")?)
                } else {
                    None
                },
                rules: fields.required("rules", |value| {
                    list(value, |rule| {
                        let fields = Fields::of(rule)?;
                        Ok(BlockStateRule {
                            if_true: fields
                                .required("if_true", |value| self.block_predicate(value))?,
                            then: fields
                                .required("then", |value| self.block_state_provider(value))?,
                        })
                    })
                })?,
            }),
            "copy_properties" => BlockStateProvider::CopyProperties(CopyPropertiesProvider {
                source: provider("source")?,
            }),
            other => return unknown("block state provider type", other),
        })
    }

    fn named_block_state_provider(&self, name: &str) -> Read<BlockStateProvider> {
        let Some(value) = self.block_state_providers.get(&super::full_name(name)) else {
            return built_in_block_state_provider(super::value::strip_namespace(name))
                .map_or_else(|| unknown("block state provider", name), Ok);
        };
        if self.open_providers.borrow().iter().any(|open| open == name) {
            return Err(format!("the block state provider {name} uses itself"));
        }
        self.open_providers.borrow_mut().push(name.to_owned());
        let provider = self.block_state_provider(value).map_err(within(name));
        self.open_providers.borrow_mut().pop();
        provider
    }

    pub(super) fn block_predicate(&self, value: &Value) -> Read<BlockPredicate> {
        let fields = Fields::of(value)?;
        let offset_blocks = || {
            Ok::<_, String>(OffsetBlocksBlockPredicate {
                offset: fields.optional("offset", offset)?,
            })
        };
        let predicates = || {
            fields.required("predicates", |value| {
                list(value, |predicate| self.block_predicate(predicate))
            })
        };
        let predicate = |name| {
            fields
                .required(name, |value| self.block_predicate(value))
                .map(Box::new)
        };
        Ok(match fields.kind("type")? {
            "true" => BlockPredicate::AlwaysTrue,
            "matching_blocks" => BlockPredicate::MatchingBlocks(MatchingBlocksBlockPredicate {
                offset: offset_blocks()?,
                blocks: fields.required("blocks", blocks)?,
            }),
            "matching_block_tag" => BlockPredicate::MatchingBlockTag(MatchingBlockTagPredicate {
                offset: offset_blocks()?,
                tag: fields.required("tag", block_tag)?,
            }),
            "matching_fluids" => BlockPredicate::MatchingFluids(MatchingFluidsBlockPredicate {
                offset: offset_blocks()?,
                fluids: fields.required("fluids", |value| {
                    holder_set(value, RegistryKey::Fluid, |name| {
                        Fluid::from_registry_key(super::value::strip_namespace(name))
                            .map(|fluid| fluid.id)
                    })
                })?,
                source: fields.optional("state", fluid_source)?.flatten(),
            }),
            "matching_biomes" => BlockPredicate::MatchingBiomes(MatchingBiomesBlockPredicate {
                biomes: fields.required("biomes", |value| self.biomes(value))?,
            }),
            "has_sturdy_face" => BlockPredicate::HasSturdyFace(HasSturdyFacePredicate {
                offset: offset_blocks()?,
                direction: fields.required("direction", parsed)?,
            }),
            "solid" => BlockPredicate::Solid(SolidBlockPredicate {
                offset: offset_blocks()?,
            }),
            "replaceable" => BlockPredicate::Replaceable(ReplaceableBlockPredicate {
                offset: offset_blocks()?,
            }),
            "would_survive" => BlockPredicate::WouldSurvive(WouldSurviveBlockPredicate {
                offset: offset_blocks()?,
                state: fields.required("state", block_state_codec)?,
            }),
            "inside_world_bounds" => {
                BlockPredicate::InsideWorldBounds(InsideWorldBoundsBlockPredicate {
                    offset: fields.optional("offset", offset)?.unwrap_or_default(),
                })
            }
            "height_range" => BlockPredicate::HeightRange(HeightRangeBlockPredicate {
                min_inclusive: fields.required("min_inclusive", parsed)?,
                max_inclusive: fields.required("max_inclusive", parsed)?,
            }),
            "below_heightmap" => BlockPredicate::BelowHeightmap(BelowHeightmapBlockPredicate {
                heightmap: fields.required("heightmap", parsed)?,
            }),
            "any_of" => BlockPredicate::AnyOf(AnyOfBlockPredicate {
                predicates: predicates()?,
            }),
            "all_of" => BlockPredicate::AllOf(AllOfBlockPredicate {
                predicates: predicates()?,
            }),
            "not" => BlockPredicate::Not(NotBlockPredicate {
                predicate: predicate("predicate")?,
            }),
            "volume_match" => {
                let min = fields.required("min", offset)?;
                let max = fields.required("max", offset)?;
                if min.x > max.x || min.y > max.y || min.z > max.z {
                    return Err("min bound cannot be larger than max bound".into());
                }
                BlockPredicate::VolumeMatch(VolumeMatchBlockPredicate {
                    min,
                    max,
                    predicate: predicate("match")?,
                })
            }
            "unobstructed" => BlockPredicate::Unobstructed(UnobstructedBlockPredicate {
                offset: fields.optional("offset", super::value::vector)?,
            }),
            other => return unknown("block predicate type", other),
        })
    }

    fn biomes(&self, value: &Value) -> Read<HolderSet> {
        holder_set(value, RegistryKey::WorldgenBiome, |name| {
            let added = self.biome_ids.get(&super::full_name(name)).copied();
            added
                .or_else(|| {
                    Biome::built_in_from_name(super::value::strip_namespace(name))
                        .map(|biome| biome.id)
                })
                .map(u16::from)
        })
    }
}

/// The `state` of a fluid predicate, vanilla's `StatePropertiesPredicate`.
fn fluid_source(value: &Value) -> Read<Option<bool>> {
    let fields = Fields::of(value)?;
    if let Some((property, _)) = fields.iter().find(|(property, _)| *property != "source") {
        return Err(format!(
            "the property {property} of fluids can't be tested yet"
        ));
    }
    fields.optional("source", |value| match string(value)? {
        "true" => Ok(true),
        "false" => Ok(false),
        other => unknown("value", other),
    })
}

pub(super) fn block_state_codec(value: &Value) -> Read<BlockStateCodec> {
    // Checks the properties as well.
    block_state(value)?;
    let (name, properties) = match value.as_object() {
        Some(state) => (
            Fields::of(value)?.required("id", block)?,
            state.get("properties").map(parsed).transpose()?,
        ),
        None => (block(value)?, None),
    };
    Ok(BlockStateCodec { name, properties })
}

fn noise_base(fields: Fields) -> Read<NoiseBlockStateProviderBase> {
    Ok(NoiseBlockStateProviderBase {
        seed: fields.required("seed", parsed)?,
        noise: fields.required("noise", noise)?,
        scale: fields.required("scale", float(f32::MIN_POSITIVE..=f32::MAX))?,
    })
}

fn noise_provider(fields: Fields) -> Read<NoiseBlockStateProvider> {
    Ok(NoiseBlockStateProvider {
        base: noise_base(fields)?,
        states: fields.required("states", block_states)?,
    })
}

/// How many states a dual noise mixes: `{min_inclusive, max_inclusive}`, two numbers or one.
fn variety(value: &Value) -> Read<[u32; 2]> {
    let limit = int(1..=64);
    let [min, max] = if let Ok(fields) = Fields::of(value) {
        [
            fields.required("min_inclusive", &limit)?,
            fields.required("max_inclusive", &limit)?,
        ]
    } else if let Some([min, max]) = value.as_array().map(Vec::as_slice) {
        [limit(min)?, limit(max)?]
    } else {
        [limit(value)?; 2]
    };
    if min > max {
        return Err("min_inclusive must be less than or equal to max_inclusive".into());
    }
    Ok([min.unsigned_abs(), max.unsigned_abs()])
}

/// Vanilla's `NormalNoise.DIRECT_CODEC`, as the amplitudes that its older form
/// (`NormalNoise.createParity`) needs for the same noise.
fn noise(value: &Value) -> Read<DoublePerlinNoiseParametersCodec> {
    const MAX_OCTAVE_COUNT: i32 = 32;
    const MAX_AMPLITUDE: f64 = 1_000_000.0;

    let fields = Fields::of(value)?;
    let first_octave = fields.required("base_octave", int(-MAX_OCTAVE_COUNT..=MAX_OCTAVE_COUNT))?;
    let octave_count = fields.or("octave_count", 1, int(1..=MAX_OCTAVE_COUNT))?;
    let base_amplitude = fields.or("base_amplitude", 1.0, double(1.0e-5..=MAX_AMPLITUDE))?;
    let modifiers = fields.optional("amplitude_modifiers", |value| {
        list(value, double(0.0..=MAX_AMPLITUDE))
    })?;
    let mut amplitudes = modifiers
        .filter(|modifiers| !modifiers.is_empty())
        .unwrap_or_else(|| vec![1.0; octave_count as usize]);
    if amplitudes.len() != octave_count as usize {
        return Err(format!(
            "amplitude_modifiers must have {octave_count} entries"
        ));
    }

    let scale = match value.get("normalize") {
        None | Some(Value::Bool(true)) => base_amplitude * normalization_ratio(&amplitudes),
        Some(Value::Bool(false)) => {
            let highest_octave = 2.0f64.powi(octave_count - 1) / (2.0f64.powi(octave_count) - 1.0);
            base_amplitude * normalization_ratio(&amplitudes) / highest_octave
        }
        Some(Value::String(mode)) if mode == "legacy" => base_amplitude * base_amplitude,
        Some(other) => return Err(format!("normalize: expected a boolean, but got {other}")),
    };
    // The base amplitudes of vanilla's own files undo the ratio, except for rounding.
    if (scale - 1.0).abs() > 1.0e-9 {
        for amplitude in &mut amplitudes {
            *amplitude *= scale;
        }
    }
    Ok(DoublePerlinNoiseParametersCodec {
        first_octave,
        amplitudes,
    })
}

/// Vanilla's `NormalNoise.computeNormalizationFactor` divided by
/// `computeParityNormalizationFactor`, which Puffkin's noise uses.
fn normalization_ratio(amplitudes: &[f64]) -> f64 {
    const OCTAVE_DEVIATION: f64 = 0.270_224_783_124_521_1;

    let used = |amplitude: &f64| *amplitude != 0.0;
    let (Some(first), Some(last)) = (
        amplitudes.iter().position(used),
        amplitudes.iter().rposition(used),
    ) else {
        return 0.0;
    };
    let octaves = || {
        amplitudes
            .iter()
            .enumerate()
            .map(|(index, amplitude)| amplitude * 0.5f64.powi(index as i32))
    };
    let target = octaves().sum::<f64>() / 3.0;
    let variance = octaves()
        .map(|octave| (OCTAVE_DEVIATION * octave).powi(2))
        .sum::<f64>();
    let factor = target / (variance.sqrt() * 2.0f64.sqrt());

    let expected_deviation = 0.1 * (1.0 + 1.0 / (last - first + 1) as f64);
    factor * expected_deviation * 6.0
}

pub(super) fn rule_test(value: &Value) -> Read<RuleTest> {
    let fields = Fields::of(value)?;
    let block_id = || fields.required("block", block).map(|block| block.id);
    let state_id = || {
        fields
            .required("block_state", block_state)
            .map(|state| state.id)
    };
    // Vanilla doesn't limit it.
    let chance = || fields.required("probability", parsed);
    let rules = || fields.required("rules", |value| list(value, rule_test));
    Ok(match fields.kind("predicate_type")? {
        "always_true" => RuleTest::AlwaysTrue,
        "block_match" => RuleTest::BlockMatch(BlockMatchRuleTest { block: block_id()? }),
        "blockstate_match" => RuleTest::BlockStateMatch(BlockStateMatchRuleTest {
            block_state: state_id()?,
        }),
        "tag_match" => RuleTest::TagMatch(TagMatchRuleTest {
            tag: fields.required("tag", block_tag)?,
        }),
        "random_block_match" => RuleTest::RandomBlockMatch(RandomBlockMatchRuleTest {
            block: block_id()?,
            probability: chance()?,
        }),
        "random_blockstate_match" => {
            RuleTest::RandomBlockStateMatch(RandomBlockStateMatchRuleTest {
                block_state: state_id()?,
                probability: chance()?,
            })
        }
        "any_of" => RuleTest::AnyOf(rules()?),
        "all_of" => RuleTest::AllOf(rules()?),
        "not" => RuleTest::Not(Box::new(fields.required("rule", rule_test)?)),
        "height_match" => RuleTest::HeightMatch {
            min_inclusive: fields.required("min_inclusive", any_int)?,
            max_inclusive: fields.required("max_inclusive", any_int)?,
        },
        other => return unknown("rule test", other),
    })
}

/// Vanilla's `HeightProvider.CODEC`: a height, or a provider with its type.
pub(super) fn height_provider(value: &Value) -> Read<HeightProvider> {
    let fields = Fields::of(value)?;
    let constant = |height: YOffset| {
        HeightProvider::Uniform(UniformHeightProvider {
            min_inclusive: height,
            max_inclusive: height,
        })
    };
    if !fields.has("type") {
        return parsed(value).map(constant);
    }
    let min = || fields.required("min_inclusive", parsed);
    let max = || fields.required("max_inclusive", parsed);
    let inner = || fields.optional("inner", int(1..=i32::MAX));
    Ok(match fields.kind("type")? {
        "constant" => constant(fields.required("value", parsed)?),
        "uniform" => HeightProvider::Uniform(UniformHeightProvider {
            min_inclusive: min()?,
            max_inclusive: max()?,
        }),
        "biased_to_bottom" => HeightProvider::BiasedToBottom(BiasedToBottomHeightProvider {
            min_inclusive: min()?,
            max_inclusive: max()?,
            inner: inner()?.unwrap_or(1),
        }),
        "very_biased_to_bottom" => {
            HeightProvider::VeryBiasedToBottom(VeryBiasedToBottomHeightProvider {
                min_inclusive: min()?,
                max_inclusive: max()?,
                inner: inner()?.and_then(|inner| NonZero::new(inner.unsigned_abs())),
            })
        }
        "trapezoid" => HeightProvider::Trapezoid(TrapezoidHeightProvider {
            min_inclusive: min()?,
            max_inclusive: max()?,
            plateau: fields.optional("plateau", any_int)?,
        }),
        "weighted_list" => {
            HeightProvider::WeightedList(fields.required("distribution", |value| {
                weighted_list(value, height_provider)
            })?)
        }
        other => return unknown("height provider type", other),
    })
}

pub(super) fn vertical_direction(value: &Value) -> Read<BlockDirection> {
    match parsed(value)? {
        direction @ (BlockDirection::Up | BlockDirection::Down) => Ok(direction),
        _ => Err("expected up or down".into()),
    }
}
