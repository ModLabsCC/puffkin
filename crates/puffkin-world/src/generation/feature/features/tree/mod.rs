use decorator::{DecoratorContext, TreeDecorator};
use foliage::FoliagePlacer;
use puffkin_data::block_properties::{BlockProperties, OakLeavesLikeProperties};
use puffkin_data::tag::Taggable;
use puffkin_data::{BlockId, BlockState, Property, tag};
use puffkin_util::{math::position::BlockPos, random::RandomGenerator};
use root::RootPlacer;

use trunk::TrunkPlacer;

use super::java_hash_set::JavaBlockPosHashSet;
use crate::generation::block_shape::{BlockShape, update_shape_at_edge};
use crate::generation::proto_chunk::GenerationCache;
use crate::generation::{block_state_provider::BlockStateProvider, feature::size::FeatureSize};
use crate::world::{BlockFlags, WorldPortalExt};

pub mod decorator;
pub mod foliage;
pub mod root;
pub mod trunk;

#[derive(Debug)]
pub struct TreeFeature {
    pub trunk_provider: BlockStateProvider,
    pub trunk_placer: TrunkPlacer,
    pub foliage_provider: BlockStateProvider,
    pub foliage_placer: FoliagePlacer,
    pub minimum_size: FeatureSize,
    pub ignore_vines: bool,
    pub decorators: Vec<TreeDecorator>,
    pub below_trunk_provider: BlockStateProvider,
    pub root_placer: Option<RootPlacer>,
}

/// Vanilla `FoliagePlacer.FoliageAttachment`: where a trunk carries leaves.
pub struct FoliageAttachment {
    pub pos: BlockPos,
    pub radius_offset: i32,
    pub double_trunk: bool,
}

impl FoliageAttachment {
    #[must_use]
    pub const fn new(pos: BlockPos, radius_offset: i32, double_trunk: bool) -> Self {
        Self {
            pos,
            radius_offset,
            double_trunk,
        }
    }
}

/// A tree while it grows: the level around it and the blocks it has set so far.
pub struct GrowingTree<'a, T: GenerationCache> {
    pub level: &'a mut T,
    pub block_registry: &'a dyn WorldPortalExt,
    pub random: &'a mut RandomGenerator,
    pub feature: &'a TreeFeature,
    pub roots: JavaBlockPosHashSet,
    pub trunks: JavaBlockPosHashSet,
    pub foliage: JavaBlockPosHashSet,
}

impl<T: GenerationCache> GrowingTree<'_, T> {
    fn state(&mut self, provider: &BlockStateProvider, pos: BlockPos) -> &'static BlockState {
        provider.get(self.random, pos, self.level, self.block_registry)
    }

    pub fn set_root(&mut self, pos: BlockPos, state: &'static BlockState) {
        self.roots.insert(pos);
        self.level.set_known_shape(&pos.0, state);
    }

    fn set_trunk(&mut self, pos: BlockPos, state: &'static BlockState) {
        self.trunks.insert(pos);
        self.level.set_known_shape(&pos.0, state);
    }

    fn set_foliage(&mut self, pos: BlockPos, state: &'static BlockState) {
        self.foliage.insert(pos);
        self.level.set_known_shape(&pos.0, state);
    }
}

impl TreeFeature {
    /// How a tree sets its blocks in a running world. Leaves keep the distance the tree gave them.
    pub const BLOCK_UPDATE_FLAGS: BlockFlags =
        BlockFlags::NOTIFY_ALL.union(BlockFlags::UPDATE_KNOWN_SHAPE);

    pub fn generate<T: GenerationCache>(
        &self,
        block_registry: &dyn WorldPortalExt,
        chunk: &mut T,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        let mut tree = GrowingTree {
            level: chunk,
            block_registry,
            random,
            feature: self,
            roots: JavaBlockPosHashSet::new(),
            trunks: JavaBlockPosHashSet::new(),
            foliage: JavaBlockPosHashSet::new(),
        };
        if !self.place(&mut tree, pos) || (tree.trunks.is_empty() && tree.foliage.is_empty()) {
            return false;
        }

        let GrowingTree {
            level: chunk,
            random,
            roots,
            trunks,
            foliage,
            ..
        } = tree;
        let roots = roots.into_vec();
        let trunks = trunks.into_vec();
        let foliage = foliage.into_vec();
        let decorations = if self.decorators.is_empty() {
            Vec::new()
        } else {
            let [logs, leaves, roots] = [&trunks, &foliage, &roots].map(|positions| {
                let mut sorted = positions.clone();
                sorted.sort_by_key(|pos| pos.0.y);
                sorted
            });
            let mut context =
                DecoratorContext::new(chunk, block_registry, random, &logs, &leaves, &roots);
            for decorator in &self.decorators {
                decorator.place(&mut context);
            }
            context.decorations
        };

        let placed = [&roots, &trunks, &foliage, &decorations];
        let Some(shape) = BlockShape::around(placed.into_iter().flatten()) else {
            return false;
        };
        let mut shape = Self::update_leaves(chunk, shape, &trunks, &roots, &decorations);
        for pos in &foliage {
            shape.fill(*pos);
        }
        update_shape_at_edge(chunk, block_registry, &shape);
        true
    }

    /// Vanilla `TreeFeature.updateLeaves`: gives the leaves their distance to the next log and
    /// returns the shape of the tree.
    fn update_leaves<T: GenerationCache>(
        chunk: &mut T,
        mut shape: BlockShape,
        logs: &[BlockPos],
        roots: &[BlockPos],
        decorations: &[BlockPos],
    ) -> BlockShape {
        for pos in logs.iter().chain(decorations).chain(roots) {
            shape.fill(*pos);
        }

        let mut current = logs.to_vec();
        let mut next = Vec::new();
        let mut distance = 0;

        while !current.is_empty() || !next.is_empty() {
            if current.is_empty() {
                current.append(&mut next);
                distance += 1;
            }
            let Some(pos) = current.pop() else {
                break;
            };
            let new_distance = distance + 1;

            for direction in puffkin_data::BlockDirection::all() {
                let neighbor_pos = pos.offset(direction.to_offset());
                if !shape.is_inside(neighbor_pos) || shape.is_filled(neighbor_pos) {
                    continue;
                }

                let (n_block, n_state) = chunk.get_block_and_state(&neighbor_pos);
                if n_block.has_tag(&tag::Block::MINECRAFT_PREVENTS_NEARBY_LEAF_DECAY)
                    || !OakLeavesLikeProperties::handles_block_id(n_block.id)
                {
                    continue;
                }
                let mut props = OakLeavesLikeProperties::from_state_id(n_state.id);
                if (props.distance as usize) < new_distance {
                    continue;
                }
                props.distance = new_distance as u8;
                chunk.set_known_shape(&neighbor_pos.0, &n_block.states[props.to_index() as usize]);
                shape.fill(neighbor_pos);
                if new_distance + 1 < 7 {
                    next.push(neighbor_pos);
                }
            }
        }
        shape
    }

    #[must_use]
    pub fn can_replace_or_log(state: &BlockState, id: BlockId) -> bool {
        Self::can_replace(state, id) || id.has_tag(tag::Block::MINECRAFT_LOGS)
    }

    #[must_use]
    pub fn is_air_or_leaves(state: &BlockState, id: BlockId) -> bool {
        state.is_air() || id.has_tag(tag::Block::MINECRAFT_LEAVES)
    }

    #[must_use]
    pub fn can_replace(state: &BlockState, id: BlockId) -> bool {
        state.is_air() || id.has_tag(tag::Block::MINECRAFT_REPLACEABLE_BY_TREES)
    }

    /// Vanilla `TreeFeature.doPlace`.
    fn place<T: GenerationCache>(&self, tree: &mut GrowingTree<'_, T>, origin: BlockPos) -> bool {
        let height = self.trunk_placer.get_tree_height(tree.random);
        let foliage_height = self.foliage_placer.foliage_height(tree.random, height);
        let leaf_radius = self
            .foliage_placer
            .foliage_radius(tree.random, height - foliage_height);
        let trunk_origin = self
            .root_placer
            .as_ref()
            .map_or(origin, |placer| placer.trunk_origin(origin, tree.random));

        let min_y = origin.0.y.min(trunk_origin.0.y);
        let max_y = origin.0.y.max(trunk_origin.0.y) + height + 1;
        if min_y < i32::from(tree.level.bottom_y()) + 1 || max_y > i32::from(tree.level.top_y()) {
            return false;
        }

        let clipped_height = self.max_free_tree_height(tree.level, height, trunk_origin);
        let min_clipped_height = self.minimum_size.min_clipped_height.map(i32::from);
        if clipped_height < height && min_clipped_height.is_none_or(|min| clipped_height < min) {
            return false;
        }

        if let Some(placer) = &self.root_placer
            && !placer.place_roots(tree, origin, trunk_origin)
        {
            return false;
        }

        for attachment in self
            .trunk_placer
            .place_trunk(tree, clipped_height, trunk_origin)
        {
            self.foliage_placer
                .create_foliage(tree, &attachment, foliage_height, leaf_radius);
        }
        true
    }

    fn max_free_tree_height<T: GenerationCache>(
        &self,
        level: &T,
        max_height: i32,
        origin: BlockPos,
    ) -> i32 {
        for y in 0..=max_height + 1 {
            let radius = self.minimum_size.r#type.get_radius(max_height as u32, y);
            for x in -radius..=radius {
                for z in -radius..=radius {
                    let pos = origin.add(x, y, z);
                    let block = GenerationCache::get_block_state(level, &pos.0).to_block_id();
                    if !self.trunk_placer.is_free(level, pos)
                        || !self.ignore_vines && block == BlockId::VINE
                    {
                        return y - 2;
                    }
                }
            }
        }
        max_height
    }

    /// Vanilla `TreeFeature.validTreePos`.
    pub fn valid_tree_pos<T: GenerationCache>(level: &T, pos: BlockPos) -> bool {
        let state = GenerationCache::get_block_state(level, &pos.0);
        Self::can_replace(state.to_state(), state.to_block_id())
    }
}

/// The state with `property`, or as it is when the block doesn't have that property.
pub(super) fn try_with_property(
    state: &'static BlockState,
    property: Property,
) -> &'static BlockState {
    state
        .id
        .to_block()
        .with_property(state.id, property)
        .map_or(state, puffkin_data::BlockStateId::to_state)
}
