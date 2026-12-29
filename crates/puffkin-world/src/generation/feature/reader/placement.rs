//! The placement modifiers of placed features.

use serde_json::Value;

use super::FeatureReader;
use super::providers::{height_provider, vertical_direction};
use super::value::{
    Fields, Read, any_int, block_pos, boolean, double, int, int_provider, non_empty_list, parsed,
    probability, unknown,
};
use crate::generation::feature::placed_features::{
    BiomePlacementModifier, BlockFilterPlacementModifier, CountOnEveryLayerPlacementModifier,
    CountPlacementModifier, CuboidPlacementModifier, EnvironmentScanPlacementModifier,
    HeightRangePlacementModifier, HeightmapPlacementModifier, NoiseBasedCountPlacementModifier,
    NoiseThresholdCountPlacementModifier, OffsetPlacementModifier, PlacementModifier,
    RarityFilterPlacementModifier, SquarePlacementModifier,
    SurfaceThresholdFilterPlacementModifier, SurfaceWaterDepthFilterPlacementModifier,
};

impl FeatureReader<'_> {
    pub(super) fn placement_modifier(&self, value: &Value) -> Read<PlacementModifier> {
        let fields = Fields::of(value)?;
        let predicate = |name| fields.required(name, |predicate| self.block_predicate(predicate));
        let any_double = double(f64::MIN..=f64::MAX);
        let axis = |name| fields.required(name, int_provider(-16..=16));
        Ok(match fields.kind("type")? {
            "biome" => PlacementModifier::Biome(BiomePlacementModifier),
            "in_square" => PlacementModifier::InSquare(SquarePlacementModifier),
            "block_predicate_filter" => {
                PlacementModifier::BlockPredicateFilter(BlockFilterPlacementModifier {
                    predicate: predicate("predicate")?,
                })
            }
            "rarity_filter" => PlacementModifier::RarityFilter(RarityFilterPlacementModifier {
                chance: fields.required("chance", int(1..=i32::MAX))?.unsigned_abs(),
            }),
            "random_chance" => {
                PlacementModifier::RandomChance(fields.required("chance", probability)?)
            }
            "surface_relative_threshold_filter" => {
                PlacementModifier::SurfaceRelativeThresholdFilter(
                    SurfaceThresholdFilterPlacementModifier {
                        heightmap: fields.required("heightmap", parsed)?,
                        min_inclusive: fields.optional("min_inclusive", any_int)?,
                        max_inclusive: fields.optional("max_inclusive", any_int)?,
                    },
                )
            }
            "surface_water_depth_filter" => PlacementModifier::SurfaceWaterDepthFilter(
                SurfaceWaterDepthFilterPlacementModifier {
                    max_water_depth: fields.required("max_water_depth", any_int)?,
                },
            ),
            "count" => PlacementModifier::Count(CountPlacementModifier {
                count: fields.required("count", int_provider(0..=4096))?,
            }),
            "count_on_every_layer" => {
                PlacementModifier::CountOnEveryLayer(CountOnEveryLayerPlacementModifier {
                    count: fields.required("count", int_provider(0..=256))?,
                })
            }
            "noise_based_count" => {
                PlacementModifier::NoiseBasedCount(NoiseBasedCountPlacementModifier {
                    to_count_ratio: fields.required("noise_to_count_ratio", any_int)?,
                    factor: fields.required("noise_factor", &any_double)?,
                    offset: fields.or("noise_offset", 0.0, &any_double)?,
                })
            }
            "noise_threshold_count" => {
                PlacementModifier::NoiseThresholdCount(NoiseThresholdCountPlacementModifier {
                    noise_level: fields.required("noise_level", &any_double)?,
                    below_noise: fields.required("below_noise", any_int)?,
                    above_noise: fields.required("above_noise", any_int)?,
                })
            }
            "environment_scan" => {
                PlacementModifier::EnvironmentScan(EnvironmentScanPlacementModifier {
                    direction_of_search: fields
                        .required("direction_of_search", vertical_direction)?,
                    target_condition: predicate("target_condition")?,
                    allowed_search_condition: fields
                        .optional("allowed_search_condition", |predicate| {
                            self.block_predicate(predicate)
                        })?,
                    max_steps: fields.required("max_steps", int(1..=32))?,
                })
            }
            "heightmap" => PlacementModifier::Heightmap(HeightmapPlacementModifier {
                heightmap: fields.required("heightmap", parsed)?,
            }),
            "height_range" => PlacementModifier::HeightRange(HeightRangePlacementModifier {
                height: fields.required("height", height_provider)?,
            }),
            "offset" => PlacementModifier::Offset(OffsetPlacementModifier {
                x: axis("x")?,
                y: axis("y")?,
                z: axis("z")?,
            }),
            "cuboid" => PlacementModifier::Cuboid(CuboidPlacementModifier {
                xz_size: fields.required("xz_size", int_provider(1..=16))?,
                y_size: fields.required("y_size", int_provider(1..=16))?,
                include_edges: fields.or("include_edges", true, boolean)?,
                include_interior: fields.or("include_interior", true, boolean)?,
            }),
            "randomly_selected" => {
                PlacementModifier::RandomlySelected(fields.required("placements", |value| {
                    non_empty_list(value, |modifier| self.placement_modifier(modifier))
                })?)
            }
            "fixed_placement" => PlacementModifier::FixedPlacement(
                fields.required("positions", |value| non_empty_list(value, block_pos))?,
            ),
            other => return unknown("placement modifier type", other),
        })
    }
}
