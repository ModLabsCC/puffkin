use acacia::AcaciaFoliagePlacer;
use blob::BlobFoliagePlacer;
use bush::BushFoliagePlacer;
use cherry::CherryFoliagePlacer;
use dark_oak::DarkOakFoliagePlacer;
use fancy::FancyFoliagePlacer;
use mega_jungle::MegaJungleFoliagePlacer;
use mega_pine::MegaPineFoliagePlacer;
use pine::PineFoliagePlacer;
use poplar::PoplarFoliagePlacer;
use puffkin_data::block_properties::{BlockProperties, OakLeavesLikeProperties};
use puffkin_data::{BlockDirection, fluid::Fluid};
use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::{RandomGenerator, RandomImpl},
};
use random_spread::RandomSpreadFoliagePlacer;
use spruce::SpruceFoliagePlacer;

use super::{FoliageAttachment, GrowingTree, TreeFeature};
use crate::generation::proto_chunk::GenerationCache;

pub mod acacia;
pub mod blob;
pub mod bush;
pub mod cherry;
pub mod dark_oak;
pub mod fancy;
pub mod mega_jungle;
pub mod mega_pine;
pub mod pine;
pub mod poplar;
pub mod random_spread;
pub mod spruce;

/// Vanilla `Direction.Plane.HORIZONTAL`.
const HORIZONTAL: [BlockDirection; 4] = [
    BlockDirection::North,
    BlockDirection::East,
    BlockDirection::South,
    BlockDirection::West,
];

#[derive(Debug)]
pub struct FoliagePlacer {
    pub radius: IntProvider,
    pub offset: IntProvider,
    pub r#type: FoliageType,
}

#[derive(Debug)]
pub enum FoliageType {
    Blob(BlobFoliagePlacer),
    Spruce(SpruceFoliagePlacer),
    Pine(PineFoliagePlacer),
    Acacia(AcaciaFoliagePlacer),
    Bush(BushFoliagePlacer),
    Fancy(FancyFoliagePlacer),
    MegaJungle(MegaJungleFoliagePlacer),
    MegaPine(MegaPineFoliagePlacer),
    DarkOak(DarkOakFoliagePlacer),
    RandomSpread(RandomSpreadFoliagePlacer),
    Cherry(CherryFoliagePlacer),
    Poplar(PoplarFoliagePlacer),
}

impl FoliagePlacer {
    pub fn create_foliage<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        attachment: &FoliageAttachment,
        height: i32,
        radius: i32,
    ) {
        let offset = self.offset.get(tree.random);
        match &self.r#type {
            FoliageType::Blob(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::Spruce(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::Pine(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::Acacia(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::Bush(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::Fancy(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::MegaJungle(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::MegaPine(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::DarkOak(placer) => {
                placer.create_foliage(tree, attachment, radius, offset);
            }
            FoliageType::RandomSpread(placer) => {
                placer.create_foliage(tree, attachment, height, radius);
            }
            FoliageType::Cherry(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
            FoliageType::Poplar(placer) => {
                placer.create_foliage(tree, attachment, height, radius, offset);
            }
        }
    }

    pub fn foliage_radius(&self, random: &mut RandomGenerator, trunk_height: i32) -> i32 {
        let radius = self.radius.get(random);
        if matches!(self.r#type, FoliageType::Pine(_)) {
            radius + random.next_bounded_i32((trunk_height + 1).max(1))
        } else {
            radius
        }
    }

    pub fn foliage_height(&self, random: &mut RandomGenerator, tree_height: i32) -> i32 {
        match &self.r#type {
            FoliageType::Blob(placer) => placer.height,
            FoliageType::Spruce(placer) => (tree_height - placer.trunk_height.get(random)).max(4),
            FoliageType::Pine(placer) => placer.height.get(random),
            FoliageType::Acacia(_) => 0,
            FoliageType::Bush(placer) => placer.height,
            FoliageType::Fancy(placer) => placer.height,
            FoliageType::MegaJungle(placer) => placer.height,
            FoliageType::MegaPine(placer) => placer.crown_height.get(random),
            FoliageType::DarkOak(_) => 4,
            FoliageType::RandomSpread(placer) => placer.foliage_height.get(random),
            FoliageType::Cherry(placer) => placer.height.get(random),
            FoliageType::Poplar(placer) => placer.height.get(random),
        }
    }
}

/// Decides which places of a row get no leaves.
pub trait FoliageShape {
    fn should_skip_location_signed(
        &self,
        random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool {
        let dx = distance_to_trunk(dx, double_trunk);
        let dz = distance_to_trunk(dz, double_trunk);
        self.should_skip_location(random, dx, y, dz, radius, double_trunk)
    }

    fn should_skip_location(
        &self,
        random: &mut RandomGenerator,
        dx: i32,
        y: i32,
        dz: i32,
        radius: i32,
        double_trunk: bool,
    ) -> bool;
}

fn distance_to_trunk(offset: i32, double_trunk: bool) -> i32 {
    if double_trunk {
        offset.abs().min((offset - 1).abs())
    } else {
        offset.abs()
    }
}

/// The rows of the mega jungle and mega pine placers.
const fn is_outside_round_row(dx: i32, dz: i32, radius: i32) -> bool {
    dx + dz >= 7 || dx * dx + dz * dz > radius * radius
}

/// The parts that vanilla's foliage placers share.
impl<T: GenerationCache> GrowingTree<'_, T> {
    fn place_leaves_row(
        &mut self,
        shape: &impl FoliageShape,
        origin: BlockPos,
        radius: i32,
        y: i32,
        double_trunk: bool,
    ) {
        let last = radius + i32::from(double_trunk);
        for dx in -radius..=last {
            for dz in -radius..=last {
                if !shape.should_skip_location_signed(self.random, dx, y, dz, radius, double_trunk)
                {
                    self.try_place_leaf(origin.add(dx, y, dz));
                }
            }
        }
    }

    fn try_place_leaf(&mut self, pos: BlockPos) -> bool {
        let state = GenerationCache::get_block_state(self.level, &pos.0);
        let is_persistent = OakLeavesLikeProperties::handles_block_id(state.to_block_id())
            && OakLeavesLikeProperties::from_state_id(state).persistent;
        if is_persistent || !TreeFeature::valid_tree_pos(self.level, pos) {
            return false;
        }

        let leaves = self.state(&self.feature.foliage_provider, pos);
        let (fluid, fluid_state) = GenerationCache::get_fluid_and_fluid_state(self.level, &pos.0);
        let is_water_source = fluid.id == Fluid::WATER.id && fluid_state.is_source;
        let leaves = leaves.set_waterlogged(is_water_source).unwrap_or(leaves);
        self.set_foliage(pos, leaves);
        true
    }
}
