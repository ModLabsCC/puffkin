//! The features by their types.

use puffkin_data::block_properties::{BlockProperties, GlowLichenLikeProperties};
use puffkin_data::fluid::Fluid;
use puffkin_data::{BlockState, BlockStateId, Property, Rotation};
use puffkin_util::math::int_provider::{IntProvider, NormalIntProvider, UniformIntProvider};
use serde_json::Value;

use super::FeatureReader;
use super::providers::{block_state_codec, rule_test, vertical_direction};
use super::value::{
    Fields, Read, any_int, block, block_pos, block_state, blocks, boolean, byte, double, float,
    float_provider, int, int_provider, leaked_name, list, non_empty_list, parsed, probability,
    string, strip_namespace, unknown, weighted_list,
};
use crate::generation::feature::configured_features::ConfiguredFeature;
use crate::generation::feature::features::{
    bamboo::BambooFeature,
    block_column::{BlockColumnFeature, Layer},
    block_pile::BlockPileFeature,
    blue_ice::BlueIceFeature,
    bonus_chest::BonusChestFeature,
    chorus_plant::ChorusPlantFeature,
    coral::{coral_claw::CoralClawFeature, coral_tree::CoralTreeFeature},
    crevasse::CrevasseFeature,
    delta_feature::DeltaFeatureFeature,
    disk::DiskFeature,
    end_gateway::EndGatewayFeature,
    end_island::EndIslandFeature,
    end_platform::EndPlatformFeature,
    end_podium::EndPodiumFeature,
    end_spike::{EndSpikeFeature, Spike},
    fallen_tree::FallenTreeFeature,
    fill_layer::FillLayerFeature,
    forest_rock::ForestRockFeature,
    fossil::FossilFeature,
    freeze_top_layer::FreezeTopLayerFeature,
    geode::GeodeFeature,
    huge_fungus::HugeFungusFeature,
    huge_mushroom::{HugeMushroomCap, HugeMushroomFeature},
    iceberg::IcebergFeature,
    lake::LakeFeature,
    monster_room::DungeonFeature,
    multiface_growth::MultifaceGrowthFeature,
    netherrack_replace_blobs::ReplaceBlobsFeature,
    ore::{OreFeature, OreTarget},
    overlay::OverlayFeature,
    projected_random_patchy_square::ProjectedRandomPatchySquareFeature,
    random_boolean_selector::RandomBooleanFeature,
    random_neighbor_spread::RandomNeighborSpreadFeature,
    random_selector::{RandomFeature, RandomFeatureEntry},
    replace_single_block::ReplaceSingleBlockFeature,
    root_system::RootSystemFeature,
    scattered_ore::ScatteredOreFeature,
    sculk_patch::SculkPatchFeature,
    simple_block::SimpleBlockFeature,
    simple_random_selector::SimpleRandomFeature,
    single_block_pillar::SingleBlockPillarFeature,
    speleothem::{
        BaseBlockTransformer,
        cluster::{PlacementMode, PlacementOptions, SpeleothemClusterFeature},
        large::LargeSpeleothemFeature,
        single::SpeleothemFeature,
    },
    spike::SpikeFeature,
    spring_feature::SpringFeatureFeature,
    stepped_column_cluster::SteppedColumnClusterFeature,
    template::{TemplateEntry, TemplateFeature},
    underwater_magma::UnderwaterMagmaFeature,
    vegetation_patch::VegetationPatchFeature,
    vines::VinesFeature,
    void_start_platform::VoidStartPlatformFeature,
    waterlogged_vegetation_patch::WaterloggedVegetationPatchFeature,
    weighted_random_selector::{WeightedRandomFeature, WeightedRandomFeatureEntry},
};
use crate::generation::structure::template::StructureProcessor;
use crate::generation::structure::template::processor::{load_processor_list, read_processor_list};

/// Vanilla's `DimensionType.Y_SIZE`.
const DIMENSION_Y_SIZE: i32 = 4064;

impl FeatureReader<'_> {
    /// Vanilla's `Feature.DIRECT_CODEC`.
    #[expect(clippy::too_many_lines, reason = "one arm for each type")]
    pub fn configured_feature(&self, value: &Value) -> Read<ConfiguredFeature> {
        let fields = Fields::of(value)?;
        let state = |name| fields.required(name, block_state);
        let provider = |name| fields.required(name, |value| self.block_state_provider(value));
        let predicate = |name| fields.required(name, |value| self.block_predicate(value));
        let ints = |name, range| fields.required(name, int_provider(range));
        let number = |name, range| fields.required(name, int(range));
        let chance = |name| fields.required(name, probability);
        let feature = |name| fields.required(name, |value| self.placed_feature_reference(value));
        let features = || fields.required("features", |value| self.non_empty_features(value));
        let base_block = |name| state(name).map(|state| state.id.to_block());

        Ok(match fields.kind("type")? {
            "no_op" => ConfiguredFeature::NoOp,
            "blue_ice" => ConfiguredFeature::BlueIce(BlueIceFeature),
            "bonus_chest" => ConfiguredFeature::BonusChest(BonusChestFeature),
            "chorus_plant" => ConfiguredFeature::ChorusPlant(ChorusPlantFeature),
            "end_island" => ConfiguredFeature::EndIsland(EndIslandFeature),
            "end_platform" => ConfiguredFeature::EndPlatform(EndPlatformFeature),
            "freeze_top_layer" => ConfiguredFeature::FreezeTopLayer(FreezeTopLayerFeature),
            "monster_room" => ConfiguredFeature::MonsterRoom(DungeonFeature),
            "vines" => ConfiguredFeature::Vines(VinesFeature),
            "void_start_platform" => ConfiguredFeature::VoidStartPlatform(VoidStartPlatformFeature),
            "bamboo" => ConfiguredFeature::Bamboo(BambooFeature {
                probability: chance("probability")?,
            }),
            "block_blob" => ConfiguredFeature::ForestRock(ForestRockFeature {
                state: state("state")?,
                can_place_on: predicate("can_place_on")?,
            }),
            "block_column" => ConfiguredFeature::BlockColumn(BlockColumnFeature {
                layers: fields.required("layers", |value| {
                    list(value, |layer| {
                        let fields = Fields::of(layer)?;
                        Ok(Layer {
                            height: fields.required("height", int_provider(0..=i32::MAX))?,
                            provider: fields
                                .required("provider", |value| self.block_state_provider(value))?,
                        })
                    })
                })?,
                direction: fields.required("direction", parsed)?,
                allowed_placement: predicate("allowed_placement")?,
                prioritize_tip: fields.required("prioritize_tip", boolean)?,
            }),
            "block_pile" => ConfiguredFeature::BlockPile(BlockPileFeature {
                state_provider: provider("state_provider")?,
            }),
            "coral_claw" => ConfiguredFeature::CoralClaw(CoralClawFeature {
                feature: feature("feature")?,
            }),
            "coral_tree" => ConfiguredFeature::CoralTree(CoralTreeFeature {
                feature: feature("feature")?,
            }),
            "crevasse" => ConfiguredFeature::Crevasse(Box::new(CrevasseFeature {
                max_width: number("max_width", 2..=8)?,
                max_length: number("max_length", 4..=16)?,
                min_footprint: number("min_footprint", 1..=32)?,
                cursor_surface_search_range: number("cursor_surface_search_range", 1..=i32::MAX)?,
                column_surface_search_range: number("column_surface_search_range", 1..=i32::MAX)?,
                twistiness: fields.required("twistiness", float(0.0..=16.0))?,
                tapering: chance("tapering")?,
                turn_factor: chance("turn_factor")?,
                carve_depth: ints("carve_depth", 1..=i32::MAX)?,
                fill_depth: ints("fill_depth", 1..=i32::MAX)?,
                surface_block: provider("surface_block")?,
                fill_block: provider("fill_block")?,
                carvable_blocks: predicate("carvable_blocks")?,
                acceptable_barrier: predicate("acceptable_barrier")?,
            })),
            "delta_feature" => ConfiguredFeature::DeltaFeature(DeltaFeatureFeature {
                contents: state("contents")?,
                rim: state("rim")?,
                size: ints("size", 0..=16)?,
                rim_size: ints("rim_size", 0..=16)?,
            }),
            "disk" => ConfiguredFeature::Disk(DiskFeature {
                state_provider: provider("state_provider")?,
                target: predicate("target")?,
                radius: ints("radius", 0..=8)?,
                half_height: number("half_height", 0..=4)?,
            }),
            "end_gateway" => ConfiguredFeature::EndGateway(EndGatewayFeature {
                exit: fields.optional("exit", block_pos)?,
                exact: fields.required("exact", boolean)?,
            }),
            "end_podium" => ConfiguredFeature::EndPodium(EndPodiumFeature {
                active: fields.or("active", false, boolean)?,
            }),
            "end_spike" => {
                if fields.has("crystal_beam_target") {
                    return Err("crystal_beam_target doesn't work yet".into());
                }
                ConfiguredFeature::EndSpike(EndSpikeFeature {
                    crystal_invulnerable: fields.or("crystal_invulnerable", false, boolean)?,
                    spikes: fields.required("spikes", |value| list(value, spike))?,
                })
            }
            "fallen_tree" => ConfiguredFeature::FallenTree(FallenTreeFeature {
                trunk_provider: provider("trunk_provider")?,
                log_length: ints("log_length", 0..=16)?,
                stump_decorators: self.tree_decorators(fields, "stump_decorators")?,
                log_decorators: self.tree_decorators(fields, "log_decorators")?,
            }),
            "fill_layer" => ConfiguredFeature::FillLayer(FillLayerFeature {
                height: number("height", 0..=DIMENSION_Y_SIZE)?,
                state: state("state")?,
            }),
            "fossil" => ConfiguredFeature::Fossil(fossil(fields)?),
            "geode" => ConfiguredFeature::Geode(Box::new(self.geode(fields)?)),
            kind @ ("huge_brown_mushroom" | "huge_red_mushroom") => {
                ConfiguredFeature::HugeMushroom(HugeMushroomFeature {
                    cap: if kind == "huge_brown_mushroom" {
                        HugeMushroomCap::Brown
                    } else {
                        HugeMushroomCap::Red
                    },
                    cap_provider: provider("cap_provider")?,
                    stem_provider: provider("stem_provider")?,
                    foliage_radius: fields.or("foliage_radius", 2, any_int)?,
                    can_place_on: predicate("can_place_on")?,
                })
            }
            "huge_fungus" => ConfiguredFeature::HugeFungus(HugeFungusFeature {
                valid_base_block: state("valid_base_block")?,
                stem_state: state("stem_state")?,
                hat_state: state("hat_state")?,
                decor_state: state("decor_state")?,
                replaceable_blocks: predicate("replaceable_blocks")?,
                planted: fields.or("planted", false, boolean)?,
            }),
            "iceberg" => ConfiguredFeature::Iceberg(IcebergFeature {
                main_block: fields.required("state", block_state_codec)?,
            }),
            "lake" => ConfiguredFeature::Lake(LakeFeature {
                fluid: provider("fluid")?,
                barrier: provider("barrier")?,
                can_place_feature: predicate("can_place_feature")?,
                can_replace_with_air_or_fluid: predicate("can_replace_with_air_or_fluid")?,
                can_replace_with_barrier: predicate("can_replace_with_barrier")?,
            }),
            "large_speleothem" => {
                let floats = |name, range| fields.required(name, float_provider(range));
                ConfiguredFeature::LargeSpeleothem(Box::new(LargeSpeleothemFeature {
                    base_block: base_block("base_block")?,
                    replaceable_blocks: fields.required("replaceable_blocks", blocks)?,
                    floor_to_ceiling_search_range: fields.or(
                        "floor_to_ceiling_search_range",
                        30,
                        int(1..=512),
                    )?,
                    column_radius: ints("column_radius", 1..=16)?,
                    height_scale: floats("height_scale", 0.0..=20.0)?,
                    max_column_radius_to_cave_height_ratio: fields
                        .required("max_column_radius_to_cave_height_ratio", float(0.1..=1.0))?,
                    stalactite_bluntness: floats("stalactite_bluntness", 0.1..=10.0)?,
                    stalagmite_bluntness: floats("stalagmite_bluntness", 0.1..=10.0)?,
                    wind_speed: floats("wind_speed", 0.0..=2.0)?,
                    min_radius_for_wind: number("min_radius_for_wind", 0..=100)?,
                    min_bluntness_for_wind: fields
                        .required("min_bluntness_for_wind", float(0.0..=5.0))?,
                }))
            }
            "multiface_growth" => ConfiguredFeature::MultifaceGrowth(MultifaceGrowthFeature {
                place_block: fields.required("block", |value| {
                    let id = block(value)?.id;
                    if GlowLichenLikeProperties::handles_block_id(id) {
                        Ok(id)
                    } else {
                        Err("growth block should be a multiface spreadeable block".into())
                    }
                })?,
                search_range: fields.or("search_range", 10, int(1..=64))?,
                can_place_on_floor: fields.or("can_place_on_floor", false, boolean)?,
                can_place_on_ceiling: fields.or("can_place_on_ceiling", false, boolean)?,
                can_place_on_wall: fields.or("can_place_on_wall", false, boolean)?,
                chance_of_spreading: fields.or("chance_of_spreading", 0.5, probability)?,
                can_be_placed_on: fields.required("can_be_placed_on", blocks)?,
            }),
            "netherrack_replace_blobs" => {
                ConfiguredFeature::NetherrackReplaceBlobs(ReplaceBlobsFeature {
                    target: state("target")?,
                    state: state("state")?,
                    radius: ints("radius", 0..=12)?,
                })
            }
            "ore" => ConfiguredFeature::Ore(OreFeature {
                size: number("size", 0..=64)?,
                discard_chance_on_air_exposure: chance("discard_chance_on_air_exposure")?,
                targets: ore_targets(fields)?,
            }),
            "scattered_ore" => ConfiguredFeature::ScatteredOre(ScatteredOreFeature {
                size: number("size", 0..=64)?,
                discard_chance_on_air_exposure: chance("discard_chance_on_air_exposure")?,
                targets: ore_targets(fields)?,
            }),
            "replace_single_block" => {
                ConfiguredFeature::ReplaceSingleBlock(ReplaceSingleBlockFeature {
                    targets: ore_targets(fields)?,
                })
            }
            "overlay" => ConfiguredFeature::Overlay(OverlayFeature {
                features: features()?,
            }),
            "sequence" => ConfiguredFeature::Sequence(OverlayFeature {
                features: features()?,
            }),
            "simple_random_selector" => {
                ConfiguredFeature::SimpleRandomSelector(SimpleRandomFeature {
                    features: features()?,
                })
            }
            "projected_random_patchy_square" => {
                ConfiguredFeature::ProjectedRandomPatchySquare(ProjectedRandomPatchySquareFeature {
                    block: provider("block")?,
                    project_through: predicate("project_through")?,
                    size: ints("size", 1..=16)?,
                    max_projection_height: number("max_projection_height", 0..=i32::MAX)?,
                })
            }
            "random_boolean_selector" => {
                ConfiguredFeature::RandomBooleanSelector(RandomBooleanFeature {
                    feature_true: Box::new(feature("feature_true")?),
                    feature_false: Box::new(feature("feature_false")?),
                })
            }
            "random_neighbor_spread" => {
                ConfiguredFeature::RandomNeighborSpread(RandomNeighborSpreadFeature {
                    block: provider("block")?,
                    accepted_neighbors: fields.required("accepted_neighbors", blocks)?,
                    can_replace: predicate("can_replace")?,
                    attempts: ints("attempts", 1..=3000)?,
                    xz_offset: ints("xz_offset", -16..=16)?,
                    y_offset: ints("y_offset", -16..=16)?,
                })
            }
            "random_selector" => ConfiguredFeature::RandomSelector(RandomFeature {
                features: fields.required("features", |value| {
                    list(value, |entry| {
                        let fields = Fields::of(entry)?;
                        Ok(RandomFeatureEntry {
                            feature: fields.required("feature", |value| {
                                self.placed_feature_reference(value)
                            })?,
                            chance: fields.required("chance", probability)?,
                        })
                    })
                })?,
                default: Box::new(feature("default")?),
            }),
            "weighted_random_selector" => {
                let entries = fields.required("features", |value| {
                    weighted_list(value, |feature| self.placed_feature_reference(feature))
                })?;
                ConfiguredFeature::WeightedRandomSelector(WeightedRandomFeature {
                    total_weight: entries.iter().map(|entry| entry.weight).sum(),
                    features: entries
                        .into_iter()
                        .map(|entry| WeightedRandomFeatureEntry {
                            feature: entry.data,
                            weight: entry.weight,
                        })
                        .collect(),
                })
            }
            "root_system" => ConfiguredFeature::RootSystem(RootSystemFeature {
                feature: Box::new(feature("feature")?),
                required_vertical_space_for_tree: number(
                    "required_vertical_space_for_tree",
                    1..=64,
                )?,
                level_test_distance: number("level_test_distance", 0..=16)?,
                max_level_deviation: number("max_level_deviation", 0..=64)?,
                root_radius: number("root_radius", 1..=64)?,
                root_replaceable: fields.required("root_replaceable", blocks)?,
                root_state_provider: provider("root_state_provider")?,
                root_placement_attempts: number("root_placement_attempts", 1..=256)?,
                root_column_max_height: number("root_column_max_height", 1..=4096)?,
                hanging_root_radius: number("hanging_root_radius", 1..=64)?,
                hanging_roots_vertical_span: number("hanging_roots_vertical_span", 1..=16)?,
                hanging_root_state_provider: provider("hanging_root_state_provider")?,
                hanging_root_placement_attempts: number(
                    "hanging_root_placement_attempts",
                    1..=256,
                )?,
                allowed_vertical_water_for_tree: number("allowed_vertical_water_for_tree", 1..=64)?,
                allowed_tree_position: predicate("allowed_tree_position")?,
            }),
            "sculk_patch" => ConfiguredFeature::SculkPatch(SculkPatchFeature {
                charge_count: number("charge_count", 1..=32)?,
                amount_per_charge: number("amount_per_charge", 1..=500)?,
                spread_attempts: number("spread_attempts", 1..=64)?,
                growth_rounds: number("growth_rounds", 0..=8)?,
                spread_rounds: number("spread_rounds", 0..=8)?,
            }),
            "simple_block" => ConfiguredFeature::SimpleBlock(SimpleBlockFeature {
                to_place: provider("to_place")?,
                schedule_tick: fields.or("schedule_tick", false, boolean)?,
            }),
            "single_block_pillar" => {
                ConfiguredFeature::SingleBlockPillar(SingleBlockPillarFeature {
                    block: provider("block")?,
                    can_replace: fields
                        .optional("can_replace", |value| self.block_predicate(value))?
                        .unwrap_or(crate::generation::block_predicate::BlockPredicate::AlwaysTrue),
                    direction: fields.required("direction", vertical_direction)?,
                    chance_to_continue: fields.or("chance_to_continue", 1.0, probability)?,
                    cap_feature: fields
                        .optional("cap_feature", |value| self.placed_feature_reference(value))?,
                })
            }
            "speleothem" => ConfiguredFeature::Speleothem(SpeleothemFeature {
                base_block: base_block("base_block")?,
                pointed_block: base_block("pointed_block")?,
                replaceable_blocks: fields.required("replaceable_blocks", blocks)?,
                chance_of_taller_generation: fields.or(
                    "chance_of_taller_generation",
                    0.2,
                    probability,
                )?,
                chance_of_directional_spread: fields.or(
                    "chance_of_directional_spread",
                    0.7,
                    probability,
                )?,
                chance_of_spread_radius2: fields.or(
                    "chance_of_spread_radius2",
                    0.5,
                    probability,
                )?,
                chance_of_spread_radius3: fields.or(
                    "chance_of_spread_radius3",
                    0.5,
                    probability,
                )?,
            }),
            "speleothem_cluster" => {
                let floats = |name| fields.required(name, float_provider(0.0..=2.0));
                ConfiguredFeature::SpeleothemCluster(Box::new(SpeleothemClusterFeature {
                    base_block: base_block("base_block")?,
                    pointed_block: base_block("pointed_block")?,
                    replaceable_blocks: fields.required("replaceable_blocks", blocks)?,
                    floor_to_ceiling_search_range: number(
                        "floor_to_ceiling_search_range",
                        1..=512,
                    )?,
                    height: ints("height", 1..=128)?,
                    radius: ints("radius", 1..=128)?,
                    max_stalagmite_stalactite_height_diff: number(
                        "max_stalagmite_stalactite_height_diff",
                        0..=64,
                    )?,
                    height_deviation: number("height_deviation", 1..=64)?,
                    speleothem_block_layer_thickness: ints(
                        "speleothem_block_layer_thickness",
                        0..=128,
                    )?,
                    density: floats("density")?,
                    wetness: floats("wetness")?,
                    chance_of_speleothem_at_max_distance_from_center: chance(
                        "chance_of_speleothem_at_max_distance_from_center",
                    )?,
                    max_distance_from_edge_affecting_chance_of_speleothem: number(
                        "max_distance_from_edge_affecting_chance_of_speleothem",
                        1..=64,
                    )?,
                    max_distance_from_center_affecting_height_bias: number(
                        "max_distance_from_center_affecting_height_bias",
                        1..=64,
                    )?,
                    placement_options: fields.or(
                        "placement_options",
                        PlacementOptions::DEFAULT,
                        placement_options,
                    )?,
                }))
            }
            "spike" => ConfiguredFeature::Spike(SpikeFeature {
                state: state("state")?,
                can_place_on: predicate("can_place_on")?,
                can_replace: predicate("can_replace")?,
            }),
            "spring_feature" => ConfiguredFeature::SpringFeature(SpringFeatureFeature {
                state: fields.required("state", fluid_block)?,
                requires_block_below: fields.or("requires_block_below", true, boolean)?,
                rock_count: fields.or("rock_count", 4, any_int)?,
                hole_count: fields.or("hole_count", 1, any_int)?,
                valid_blocks: fields.required("valid_blocks", blocks)?,
            }),
            "stepped_column_cluster" => {
                ConfiguredFeature::SteppedColumnCluster(SteppedColumnClusterFeature {
                    block: provider("block")?,
                    continue_through: predicate("continue_through")?,
                    can_replace: predicate("can_replace")?,
                    cannot_place_on: fields.required("cannot_place_on", blocks)?,
                    cluster_reach: ints("cluster_reach", 0..=13)?,
                    column_count: ints("column_count", 1..=150)?,
                    column_reach: ints("column_reach", 0..=3)?,
                    height: ints("height", 1..=10)?,
                })
            }
            "template" => ConfiguredFeature::Template(TemplateFeature {
                templates: fields
                    .required("templates", |value| weighted_list(value, template_entry))?
                    .into_iter()
                    .map(|entry| TemplateEntry {
                        weight: entry.weight,
                        ..entry.data
                    })
                    .collect(),
                processors: fields.or("processors", Vec::new(), processors)?,
            }),
            "tree" => ConfiguredFeature::Tree(Box::new(self.tree(fields)?)),
            "underwater_magma" => ConfiguredFeature::UnderwaterMagma(UnderwaterMagmaFeature {
                floor_search_range: number("floor_search_range", 0..=512)?,
                placement_radius: number("placement_radius_around_floor", 0..=64)?,
                placement_probability: chance("placement_probability_per_valid_position")?,
            }),
            "vegetation_patch" => {
                ConfiguredFeature::VegetationPatch(self.vegetation_patch(fields)?)
            }
            "waterlogged_vegetation_patch" => {
                ConfiguredFeature::WaterloggedVegetationPatch(WaterloggedVegetationPatchFeature {
                    base: self.vegetation_patch(fields)?,
                })
            }
            other => return unknown("feature type", other),
        })
    }

    fn vegetation_patch(&self, fields: Fields) -> Read<VegetationPatchFeature> {
        Ok(VegetationPatchFeature {
            replaceable: fields.required("replaceable", blocks)?,
            ground_state: fields
                .required("ground_state", |value| self.block_state_provider(value))?,
            vegetation_feature: Box::new(fields.required("vegetation_feature", |value| {
                self.placed_feature_reference(value)
            })?),
            surface: fields.required("surface", parsed)?,
            depth: fields.required("depth", int_provider(1..=128))?,
            extra_bottom_block_chance: fields.required("extra_bottom_block_chance", probability)?,
            vertical_range: fields.required("vertical_range", int(1..=256))?,
            vegetation_chance: fields.required("vegetation_chance", probability)?,
            xz_radius: fields.required("xz_radius", int_provider(i32::MIN..=i32::MAX))?,
            extra_edge_column_chance: fields.required("extra_edge_column_chance", probability)?,
        })
    }

    fn geode(&self, fields: Fields) -> Read<GeodeFeature> {
        let block_settings = fields.required("blocks", Fields::of)?;
        let layers = fields.required("layers", Fields::of)?;
        let crack = fields.required("crack", Fields::of)?;
        let provider =
            |name| block_settings.required(name, |value| self.block_state_provider(value));
        let layer = |name, default| layers.or(name, default, double(0.01..=50.0));
        let chance = |name, default| fields.or(name, default, double(0.0..=1.0));
        let uniform = |min_inclusive, max_inclusive| {
            IntProvider::Object(NormalIntProvider::Uniform(UniformIntProvider {
                min_inclusive,
                max_inclusive,
            }))
        };
        Ok(GeodeFeature {
            filling_provider: provider("filling_provider")?,
            inner_layer_provider: provider("inner_layer_provider")?,
            alternate_inner_layer_provider: provider("alternate_inner_layer_provider")?,
            middle_layer_provider: provider("middle_layer_provider")?,
            outer_layer_provider: provider("outer_layer_provider")?,
            inner_placements: block_settings.required("inner_placements", |value| {
                non_empty_list(value, block_state_codec)
            })?,
            cannot_replace: block_settings.required("cannot_replace", blocks)?,
            invalid_blocks: block_settings.required("invalid_blocks", blocks)?,
            filling: layer("filling", 1.7)?,
            inner_layer: layer("inner_layer", 2.2)?,
            middle_layer: layer("middle_layer", 3.2)?,
            outer_layer: layer("outer_layer", 4.2)?,
            generate_crack_chance: crack.or("generate_crack_chance", 1.0, double(0.0..=1.0))?,
            base_crack_size: crack.or("base_crack_size", 2.0, double(0.0..=5.0))?,
            crack_point_offset: crack.or("crack_point_offset", 2, int(0..=10))?,
            use_potential_placements_chance: chance("use_potential_placements_chance", 0.35)?,
            use_alternate_layer0_chance: chance("use_alternate_layer0_chance", 0.0)?,
            placements_require_layer0_alternate: fields.or(
                "placements_require_layer0_alternate",
                true,
                boolean,
            )?,
            outer_wall_distance: fields.or(
                "outer_wall_distance",
                uniform(4, 5),
                int_provider(1..=20),
            )?,
            distribution_points: fields.or(
                "distribution_points",
                uniform(3, 4),
                int_provider(1..=20),
            )?,
            point_offset: fields.or("point_offset", uniform(1, 2), int_provider(0..=10))?,
            min_gen_offset: fields.or("min_gen_offset", -16, any_int)?,
            max_gen_offset: fields.or("max_gen_offset", 16, any_int)?,
            noise_multiplier: chance("noise_multiplier", 0.05)?,
            invalid_blocks_threshold: fields.required("invalid_blocks_threshold", any_int)?,
        })
    }
}

fn ore_targets(fields: Fields) -> Read<Vec<OreTarget>> {
    fields.required("targets", |value| {
        list(value, |target| {
            let fields = Fields::of(target)?;
            Ok(OreTarget {
                target: fields.required("target", rule_test)?,
                state: fields.required("state", block_state)?,
            })
        })
    })
}

fn spike(value: &Value) -> Read<Spike> {
    let fields = Fields::of(value)?;
    Ok(Spike {
        center_x: fields.or("centerX", 0, any_int)?,
        center_z: fields.or("centerZ", 0, any_int)?,
        radius: fields.or("radius", 0, any_int)?,
        height: fields.or("height", 0, any_int)?,
        guarded: fields.or("guarded", false, boolean)?,
    })
}

fn fossil(fields: Fields) -> Read<FossilFeature> {
    let structures = |name| fields.required(name, |value| non_empty_list(value, leaked_name));
    let feature = FossilFeature {
        fossil_structures: structures("fossil_structures")?,
        overlay_structures: structures("overlay_structures")?,
        fossil_processors: fields.required("fossil_processors", leaked_name)?,
        overlay_processors: fields.required("overlay_processors", leaked_name)?,
        max_empty_corners_allowed: fields.required("max_empty_corners_allowed", byte(0..=7))?,
    };
    if feature.fossil_structures.len() != feature.overlay_structures.len() {
        return Err("fossil structure lists must be equal lengths".into());
    }
    Ok(feature)
}

fn placement_options(value: &Value) -> Read<PlacementOptions> {
    let fields = Fields::of(value)?;
    Ok(PlacementOptions {
        placement_mode: fields.required("placement_mode", |value| {
            Ok(match string(value)? {
                "floor_and_ceiling" => PlacementMode::FloorAndCeiling,
                "floor_only" => PlacementMode::FloorOnly,
                "ceiling_only" => PlacementMode::CeilingOnly,
                other => return unknown("mode", other),
            })
        })?,
        base_block_transformer: fields.required("base_block_transformer", |value| {
            Ok(match string(value)? {
                "none" => BaseBlockTransformer::None,
                "set_attached" => BaseBlockTransformer::SetAttached,
                other => return unknown("transformer", other),
            })
        })?,
        allow_water_placement: fields.required("allow_water_placement", boolean)?,
    })
}

/// A `TemplateEntry` without its weight.
fn template_entry(value: &Value) -> Read<TemplateEntry> {
    let fields = Fields::of(value)?;
    Ok(TemplateEntry {
        id: fields.required("id", leaked_name)?,
        weight: 0,
        rotations: fields.or("rotations", Rotation::values().to_vec(), |value| {
            non_empty_list(value, |rotation| {
                Ok(match string(rotation)? {
                    "none" => Rotation::None,
                    "clockwise_90" => Rotation::Clockwise90,
                    "180" => Rotation::Rotate180,
                    "counterclockwise_90" => Rotation::CounterClockwise90,
                    other => return unknown("rotation", other),
                })
            })
        })?,
    })
}

/// Vanilla's `StructureProcessorType.LIST_CODEC`: a name or the processors themselves.
fn processors(value: &Value) -> Read<Vec<StructureProcessor>> {
    if let Some(name) = value.as_str() {
        return Ok(load_processor_list(name).to_vec());
    }
    read_processor_list(value).map_err(|error| error.to_string())
}

/// The block of a fluid state, like vanilla's `FluidState.createLegacyBlock`.
fn fluid_block(value: &Value) -> Read<&'static BlockState> {
    let fluid = |value| {
        let name = string(value)?;
        Fluid::from_registry_key(strip_namespace(name)).map_or_else(|| unknown("fluid", name), Ok)
    };
    if value.is_string() {
        return Ok(fluid(value)?.default_state().block_state_id.to_state());
    }
    let fields = Fields::of(value)?;
    let fluid = fields.required("id", fluid)?;
    let Some(source) = fluid.liquid_block_source else {
        return Err(format!("the fluid {} has no block", fluid.name));
    };
    let Some(properties) = fields.optional("properties", Fields::of)? else {
        return Ok(fluid.default_state().block_state_id.to_state());
    };

    let is_set = |name| {
        properties
            .or(name, "false", string)
            .map(|value| value == "true")
    };
    let level = if is_set("source")? {
        0
    } else {
        let amount: u8 = properties.or("level", 8, |value| {
            string(value)?
                .parse()
                .map_err(|_| format!("unknown level {value}"))
        })?;
        8 - amount.min(8) + if is_set("falling")? { 8 } else { 0 }
    };
    source
        .to_block()
        .with_property(source, Property::Level(level))
        .map(BlockStateId::to_state)
        .ok_or_else(|| format!("the block of {} has no level {level}", fluid.name))
}
