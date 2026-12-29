//! Trees and their parts.

use serde_json::Value;

use super::FeatureReader;
use super::value::{
    Fields, Read, blocks, boolean, byte, int, int_provider, list, non_empty_list, parsed,
    probability, unknown,
};
use crate::generation::feature::features::tree::{
    TreeFeature,
    decorator::{
        TreeDecorator, alter_ground::AlterGroundTreeDecorator,
        attached_to_leaves::AttachedToLeavesTreeDecorator,
        attached_to_logs::AttachedToLogsTreeDecorator, beehive::BeehiveTreeDecorator,
        cocoa::CocoaTreeDecorator, creaking_heart::CreakingHeartTreeDecorator,
        leave_vine::LeavesVineTreeDecorator, pale_moss::PaleMossTreeDecorator,
        place_on_ground::PlaceOnGroundTreeDecorator, shelf_mushroom::ShelfMushroomTreeDecorator,
        trunk_vine::TrunkVineTreeDecorator,
    },
    foliage::{
        FoliagePlacer, FoliageType, acacia::AcaciaFoliagePlacer, blob::BlobFoliagePlacer,
        bush::BushFoliagePlacer, cherry::CherryFoliagePlacer, dark_oak::DarkOakFoliagePlacer,
        fancy::FancyFoliagePlacer, mega_jungle::MegaJungleFoliagePlacer,
        mega_pine::MegaPineFoliagePlacer, pine::PineFoliagePlacer, poplar::PoplarFoliagePlacer,
        random_spread::RandomSpreadFoliagePlacer, spruce::SpruceFoliagePlacer,
    },
    root::{
        RootPlacer,
        mangrove::{AboveRootPlacement, MangroveRootPlacement, MangroveRootPlacer},
    },
    trunk::{
        TrunkPlacer, TrunkType, bending::BendingTrunkPlacer, cherry::CherryTrunkPlacer,
        dark_oak::DarkOakTrunkPlacer, fancy::FancyTrunkPlacer, forking::ForkingTrunkPlacer,
        giant::GiantTrunkPlacer, mega_jungle::MegaJungleTrunkPlacer, poplar::PoplarTrunkPlacer,
        straight::StraightTrunkPlacer, upwards_branching::UpwardsBranchingTrunkPlacer,
    },
};
use crate::generation::feature::size::{
    FeatureSize, FeatureSizeType, ThreeLayersFeatureSize, TwoLayersFeatureSize,
};
use puffkin_util::math::int_provider::{IntProvider, UniformIntProvider};

impl FeatureReader<'_> {
    pub(super) fn tree(&self, fields: Fields) -> Read<TreeFeature> {
        let provider = |name| fields.required(name, |provider| self.block_state_provider(provider));
        Ok(TreeFeature {
            trunk_provider: provider("trunk_provider")?,
            trunk_placer: fields.required("trunk_placer", trunk_placer)?,
            foliage_provider: provider("foliage_provider")?,
            foliage_placer: fields.required("foliage_placer", foliage_placer)?,
            minimum_size: fields.required("minimum_size", feature_size)?,
            ignore_vines: fields.or("ignore_vines", false, boolean)?,
            decorators: self.tree_decorators(fields, "decorators")?,
            below_trunk_provider: provider("below_trunk_provider")?,
            root_placer: fields.optional("root_placer", |placer| self.root_placer(placer))?,
        })
    }

    pub(super) fn tree_decorators(&self, fields: Fields, name: &str) -> Read<Vec<TreeDecorator>> {
        fields.required(name, |value| {
            list(value, |decorator| self.tree_decorator(decorator))
        })
    }

    fn tree_decorator(&self, value: &Value) -> Read<TreeDecorator> {
        let fields = Fields::of(value)?;
        let chance = |name| fields.required(name, probability);
        let provider = |name| fields.required(name, |provider| self.block_state_provider(provider));
        let directions = || {
            fields.required("directions", |value| {
                non_empty_list(value, |direction| parsed(direction))
            })
        };
        Ok(match fields.kind("type")? {
            "trunk_vine" => TreeDecorator::TrunkVine(TrunkVineTreeDecorator),
            "leave_vine" => TreeDecorator::LeaveVine(LeavesVineTreeDecorator {
                probability: chance("probability")?,
            }),
            "pale_moss" => TreeDecorator::PaleMoss(PaleMossTreeDecorator {
                leaves_probability: chance("leaves_probability")?,
                trunk_probability: chance("trunk_probability")?,
                ground_probability: chance("ground_probability")?,
            }),
            "creaking_heart" => TreeDecorator::CreakingHeart(CreakingHeartTreeDecorator {
                probability: chance("probability")?,
            }),
            "cocoa" => TreeDecorator::Cocoa(CocoaTreeDecorator {
                probability: chance("probability")?,
            }),
            "beehive" => TreeDecorator::Beehive(BeehiveTreeDecorator {
                probability: chance("probability")?,
            }),
            "shelf_mushroom" => TreeDecorator::ShelfMushroom(ShelfMushroomTreeDecorator {
                probability: chance("probability")?,
            }),
            "alter_ground" => TreeDecorator::AlterGround(AlterGroundTreeDecorator {
                provider: provider("provider")?,
            }),
            "attached_to_leaves" => {
                TreeDecorator::AttachedToLeaves(AttachedToLeavesTreeDecorator {
                    probability: chance("probability")?,
                    exclusion_radius_xz: fields.required("exclusion_radius_xz", int(0..=16))?,
                    exclusion_radius_y: fields.required("exclusion_radius_y", int(0..=16))?,
                    block_provider: provider("block_provider")?,
                    required_empty_blocks: fields.required("required_empty_blocks", int(1..=16))?,
                    directions: directions()?,
                })
            }
            "attached_to_logs" => TreeDecorator::AttachedToLogs(AttachedToLogsTreeDecorator {
                probability: chance("probability")?,
                block_provider: provider("block_provider")?,
                directions: directions()?,
            }),
            "place_on_ground" => TreeDecorator::PlaceOnGround(PlaceOnGroundTreeDecorator {
                tries: fields.or("tries", 128, int(1..=i32::MAX))?,
                radius: fields.or("radius", 2, int(0..=i32::MAX))?,
                height: fields.or("height", 1, int(0..=i32::MAX))?,
                block_state_provider: provider("block_state_provider")?,
            }),
            other => return unknown("tree decorator type", other),
        })
    }

    fn root_placer(&self, value: &Value) -> Read<RootPlacer> {
        let fields = Fields::of(value)?;
        match fields.kind("type")? {
            "mangrove_root_placer" => {}
            other => return unknown("root placer type", other),
        }
        let provider = |fields: Fields, name| {
            fields.required(name, |provider| self.block_state_provider(provider))
        };
        Ok(RootPlacer::Mangrove(MangroveRootPlacer {
            trunk_offset_y: fields.required("trunk_offset_y", int_provider(i32::MIN..=i32::MAX))?,
            root_provider: provider(fields, "root_provider")?,
            above_root_placement: fields.optional("above_root_placement", |value| {
                let fields = Fields::of(value)?;
                Ok(AboveRootPlacement {
                    above_root_provider: provider(fields, "above_root_provider")?,
                    above_root_placement_chance: fields
                        .required("above_root_placement_chance", probability)?,
                })
            })?,
            mangrove_root_placement: fields.required("mangrove_root_placement", |value| {
                let fields = Fields::of(value)?;
                Ok(MangroveRootPlacement {
                    can_grow_through: fields.required("can_grow_through", blocks)?,
                    muddy_roots_in: fields.required("muddy_roots_in", blocks)?,
                    muddy_roots_provider: provider(fields, "muddy_roots_provider")?,
                    max_root_width: fields.required("max_root_width", int(1..=12))?,
                    max_root_length: fields.required("max_root_length", int(1..=64))?,
                    random_skew_chance: fields.required("random_skew_chance", probability)?,
                })
            })?,
        }))
    }
}

fn trunk_placer(value: &Value) -> Read<TrunkPlacer> {
    let fields = Fields::of(value)?;
    let ints = |name, range| fields.required(name, int_provider(range));
    let r#type = match fields.kind("type")? {
        "straight_trunk_placer" => TrunkType::Straight(StraightTrunkPlacer {
            trunk_width: fields.or(
                "trunk_width",
                IntProvider::Constant(1),
                int_provider(1..=i32::MAX),
            )?,
        }),
        "forking_trunk_placer" => TrunkType::Forking(ForkingTrunkPlacer),
        "giant_trunk_placer" => TrunkType::Giant(GiantTrunkPlacer),
        "mega_jungle_trunk_placer" => TrunkType::MegaJungle(MegaJungleTrunkPlacer),
        "dark_oak_trunk_placer" => TrunkType::DarkOak(DarkOakTrunkPlacer),
        "fancy_trunk_placer" => TrunkType::Fancy(FancyTrunkPlacer),
        "bending_trunk_placer" => TrunkType::Bending(BendingTrunkPlacer {
            min_height_for_leaves: fields
                .or("min_height_for_leaves", 1, int(1..=i32::MAX))?
                .unsigned_abs(),
            bend_length: ints("bend_length", 1..=64)?,
        }),
        "upwards_branching_trunk_placer" => {
            TrunkType::UpwardsBranching(UpwardsBranchingTrunkPlacer {
                extra_branch_steps: ints("extra_branch_steps", 1..=i32::MAX)?,
                place_branch_per_log_probability: fields
                    .required("place_branch_per_log_probability", probability)?,
                extra_branch_length: ints("extra_branch_length", 0..=i32::MAX)?,
                can_grow_through: fields.required("can_grow_through", blocks)?,
            })
        }
        "cherry_trunk_placer" => TrunkType::Cherry(CherryTrunkPlacer {
            count: ints("branch_count", 1..=3)?,
            horizontal_length: ints("branch_horizontal_length", 2..=16)?,
            start_offset_from_top: fields.required("branch_start_offset_from_top", |value| {
                let start: UniformIntProvider = parsed(value)?;
                if start.min_inclusive < -16 || start.max_inclusive > 0 {
                    return Err("expected values from -16 to 0".into());
                }
                if start.max_inclusive - start.min_inclusive < 1 {
                    return Err(
                        "the starts of the branches need at least 2 different values".into(),
                    );
                }
                Ok(start)
            })?,
            end_offset_from_top: ints("branch_end_offset_from_top", -16..=16)?,
        }),
        "poplar_trunk_placer" => TrunkType::Poplar(PoplarTrunkPlacer {
            trunk_height_above_branches: ints("trunk_height_above_branches", 0..=8)?,
            branch_amount: ints("branch_amount", 1..=4)?,
        }),
        other => return unknown("trunk placer type", other),
    };
    Ok(TrunkPlacer {
        base_height: fields.required("base_height", byte(0..=32))?,
        height_rand_a: fields.required("height_rand_a", byte(0..=24))?,
        height_rand_b: fields.required("height_rand_b", byte(0..=24))?,
        r#type,
    })
}

fn foliage_placer(value: &Value) -> Read<FoliagePlacer> {
    let fields = Fields::of(value)?;
    let ints = |name, range| fields.required(name, int_provider(range));
    let chance = |name| fields.required(name, probability);
    let fixed_height = || fields.required("height", int(0..=16));
    let r#type = match fields.kind("type")? {
        "blob_foliage_placer" => FoliageType::Blob(BlobFoliagePlacer {
            height: fixed_height()?,
        }),
        "spruce_foliage_placer" => FoliageType::Spruce(SpruceFoliagePlacer {
            trunk_height: ints("trunk_height", 0..=24)?,
        }),
        "pine_foliage_placer" => FoliageType::Pine(PineFoliagePlacer {
            height: ints("height", 0..=24)?,
        }),
        "acacia_foliage_placer" => FoliageType::Acacia(AcaciaFoliagePlacer),
        "bush_foliage_placer" => FoliageType::Bush(BushFoliagePlacer {
            height: fixed_height()?,
        }),
        "fancy_foliage_placer" => FoliageType::Fancy(FancyFoliagePlacer {
            height: fixed_height()?,
        }),
        "jungle_foliage_placer" => FoliageType::MegaJungle(MegaJungleFoliagePlacer {
            height: fixed_height()?,
        }),
        "mega_pine_foliage_placer" => FoliageType::MegaPine(MegaPineFoliagePlacer {
            crown_height: ints("crown_height", 0..=24)?,
        }),
        "dark_oak_foliage_placer" => FoliageType::DarkOak(DarkOakFoliagePlacer),
        "random_spread_foliage_placer" => FoliageType::RandomSpread(RandomSpreadFoliagePlacer {
            foliage_height: ints("foliage_height", 1..=512)?,
            leaf_placement_attempts: fields.required("leaf_placement_attempts", int(0..=256))?,
        }),
        "cherry_foliage_placer" => FoliageType::Cherry(CherryFoliagePlacer {
            height: ints("height", 4..=16)?,
            wide_bottom_layer_hole_chance: chance("wide_bottom_layer_hole_chance")?,
            corner_hole_chance: chance("corner_hole_chance")?,
            hanging_leaves_chance: chance("hanging_leaves_chance")?,
            hanging_leaves_extension_chance: chance("hanging_leaves_extension_chance")?,
        }),
        "poplar_foliage_placer" => FoliageType::Poplar(PoplarFoliagePlacer {
            height: ints("height", 5..=16)?,
            side_hole_chance: chance("side_hole_chance")?,
        }),
        other => return unknown("foliage placer type", other),
    };
    Ok(FoliagePlacer {
        radius: ints("radius", 0..=16)?,
        offset: ints("offset", 0..=16)?,
        r#type,
    })
}

fn feature_size(value: &Value) -> Read<FeatureSize> {
    let fields = Fields::of(value)?;
    let size = |name, default| fields.or(name, default, byte(0..=16));
    let r#type = match fields.kind("type")? {
        "two_layers_feature_size" => FeatureSizeType::TwoLayersFeatureSize(TwoLayersFeatureSize {
            limit: fields.or("limit", 1, byte(0..=81))?,
            lower_size: size("lower_size", 0)?,
            upper_size: size("upper_size", 1)?,
        }),
        "three_layers_feature_size" => {
            FeatureSizeType::ThreeLayersFeatureSize(ThreeLayersFeatureSize {
                limit: fields.or("limit", 1, byte(0..=80))?,
                upper_limit: fields.or("upper_limit", 1, byte(0..=80))?,
                lower_size: size("lower_size", 0)?,
                middle_size: size("middle_size", 1)?,
                upper_size: size("upper_size", 1)?,
            })
        }
        other => return unknown("feature size type", other),
    };
    Ok(FeatureSize {
        min_clipped_height: fields.optional("min_clipped_height", byte(0..=80))?,
        r#type,
    })
}
