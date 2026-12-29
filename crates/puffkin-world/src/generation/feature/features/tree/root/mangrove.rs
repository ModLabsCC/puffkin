use puffkin_data::loaded_tags::HolderSet;
use puffkin_data::{
    BlockDirection, BlockState, block_properties::HorizontalFacing, tag, tag::Taggable,
};
use puffkin_util::{
    math::{int_provider::IntProvider, position::BlockPos},
    random::{RandomGenerator, RandomImpl},
};

use crate::generation::block_state_provider::BlockStateProvider;
use crate::generation::feature::features::tree::{GrowingTree, TreeFeature};
use crate::generation::proto_chunk::GenerationCache;

#[derive(Debug)]
pub struct AboveRootPlacement {
    pub above_root_provider: BlockStateProvider,
    pub above_root_placement_chance: f32,
}

#[derive(Debug)]
pub struct MangroveRootPlacement {
    pub can_grow_through: HolderSet,
    pub muddy_roots_in: HolderSet,
    pub muddy_roots_provider: BlockStateProvider,
    pub max_root_width: i32,
    pub max_root_length: i32,
    pub random_skew_chance: f32,
}

#[derive(Debug)]
pub struct MangroveRootPlacer {
    pub trunk_offset_y: IntProvider,
    pub root_provider: BlockStateProvider,
    pub above_root_placement: Option<AboveRootPlacement>,
    pub mangrove_root_placement: MangroveRootPlacement,
}

/// The roots that grow from one side of the trunk.
struct RootSimulation<'a, T: GenerationCache> {
    level: &'a T,
    random: &'a mut RandomGenerator,
    direction: HorizontalFacing,
    origin: BlockPos,
    positions: Vec<BlockPos>,
}

impl MangroveRootPlacer {
    pub fn place_roots<T: GenerationCache>(
        &self,
        tree: &mut GrowingTree<'_, T>,
        origin: BlockPos,
        trunk_origin: BlockPos,
    ) -> bool {
        for y in 0..trunk_origin.0.y - origin.0.y {
            if !self.can_place_root(tree.level, origin.up_height(y)) {
                return false;
            }
        }

        let mut roots = vec![trunk_origin.down()];
        for direction in BlockDirection::horizontal_worldgen() {
            let start = trunk_origin.offset(direction.to_offset());
            let mut simulation = RootSimulation {
                level: &*tree.level,
                random: &mut *tree.random,
                direction,
                origin: trunk_origin,
                positions: Vec::new(),
            };
            if !self.simulate_roots(&mut simulation, start, 0) {
                return false;
            }
            roots.append(&mut simulation.positions);
            roots.push(start);
        }

        for pos in roots {
            self.place_root(tree, pos);
        }
        true
    }

    fn simulate_roots<T: GenerationCache>(
        &self,
        simulation: &mut RootSimulation<'_, T>,
        pos: BlockPos,
        layer: i32,
    ) -> bool {
        let max_root_length = self.mangrove_root_placement.max_root_length;
        if layer == max_root_length || simulation.positions.len() > max_root_length as usize {
            return false;
        }
        for next in self.potential_root_positions(simulation, pos) {
            if self.can_place_root(simulation.level, next) {
                simulation.positions.push(next);
                if !self.simulate_roots(simulation, next, layer + 1) {
                    return false;
                }
            }
        }
        true
    }

    fn potential_root_positions<T: GenerationCache>(
        &self,
        simulation: &mut RootSimulation<'_, T>,
        pos: BlockPos,
    ) -> Vec<BlockPos> {
        let below = pos.down();
        let next_to = pos.offset(simulation.direction.to_offset());
        let width = pos.manhattan_distance(simulation.origin);
        let max_root_width = self.mangrove_root_placement.max_root_width;
        let random_skew_chance = self.mangrove_root_placement.random_skew_chance;

        if width > max_root_width - 3 && width <= max_root_width {
            if simulation.random.next_f32() < random_skew_chance {
                vec![below, next_to.down()]
            } else {
                vec![below]
            }
        } else if width > max_root_width || simulation.random.next_f32() < random_skew_chance {
            vec![below]
        } else if simulation.random.next_bool() {
            vec![next_to]
        } else {
            vec![below]
        }
    }

    fn can_place_root<T: GenerationCache>(&self, level: &T, pos: BlockPos) -> bool {
        let block = GenerationCache::get_block_state(level, &pos.0).to_block_id();
        TreeFeature::valid_tree_pos(level, pos)
            || self
                .mangrove_root_placement
                .can_grow_through
                .contains(block.as_u16())
    }

    fn place_root<T: GenerationCache>(&self, tree: &mut GrowingTree<'_, T>, pos: BlockPos) {
        let block = GenerationCache::get_block_state(tree.level, &pos.0).to_block_id();
        let placement = &self.mangrove_root_placement;
        if placement.muddy_roots_in.contains(block.as_u16()) {
            Self::set_potentially_waterlogged(tree, pos, &placement.muddy_roots_provider);
            return;
        }
        if !self.can_place_root(tree.level, pos) {
            return;
        }

        Self::set_potentially_waterlogged(tree, pos, &self.root_provider);
        if let Some(above_root) = &self.above_root_placement
            && tree.random.next_f32() < above_root.above_root_placement_chance
            && tree.level.is_air(&pos.up().0)
        {
            Self::set_potentially_waterlogged(tree, pos.up(), &above_root.above_root_provider);
        }
    }

    fn set_potentially_waterlogged<T: GenerationCache>(
        tree: &mut GrowingTree<'_, T>,
        pos: BlockPos,
        provider: &BlockStateProvider,
    ) {
        let state: &'static BlockState = tree.state(provider, pos);
        let (fluid, _) = GenerationCache::get_fluid_and_fluid_state(tree.level, &pos.0);
        let is_water = fluid.has_tag(&tag::Fluid::MINECRAFT_WATER);
        tree.set_root(pos, state.set_waterlogged(is_water).unwrap_or(state));
    }
}
