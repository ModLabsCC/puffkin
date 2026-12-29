use alter_ground::AlterGroundTreeDecorator;
use attached_to_leaves::AttachedToLeavesTreeDecorator;
use attached_to_logs::AttachedToLogsTreeDecorator;
use beehive::BeehiveTreeDecorator;
use cocoa::CocoaTreeDecorator;
use creaking_heart::CreakingHeartTreeDecorator;
use leave_vine::LeavesVineTreeDecorator;
use pale_moss::PaleMossTreeDecorator;
use place_on_ground::PlaceOnGroundTreeDecorator;
use puffkin_data::{
    Block, BlockDirection, BlockId, BlockState, block_properties::VineLikeProperties,
};
use puffkin_util::{math::position::BlockPos, random::RandomGenerator};
use shelf_mushroom::ShelfMushroomTreeDecorator;
use trunk_vine::TrunkVineTreeDecorator;

use crate::generation::block_state_provider::BlockStateProvider;
use crate::{generation::proto_chunk::GenerationCache, world::WorldPortalExt};

pub mod alter_ground;
pub mod attached_to_leaves;
pub mod attached_to_logs;
pub mod beehive;
pub mod cocoa;
pub mod creaking_heart;
pub mod leave_vine;
pub mod pale_moss;
pub mod place_on_ground;
pub mod shelf_mushroom;
pub mod trunk_vine;

#[derive(Debug)]
pub enum TreeDecorator {
    TrunkVine(TrunkVineTreeDecorator),
    LeaveVine(LeavesVineTreeDecorator),
    PaleMoss(PaleMossTreeDecorator),
    CreakingHeart(CreakingHeartTreeDecorator),
    Cocoa(CocoaTreeDecorator),
    Beehive(BeehiveTreeDecorator),
    AlterGround(AlterGroundTreeDecorator),
    AttachedToLeaves(AttachedToLeavesTreeDecorator),
    PlaceOnGround(PlaceOnGroundTreeDecorator),
    AttachedToLogs(AttachedToLogsTreeDecorator),
    ShelfMushroom(ShelfMushroomTreeDecorator),
}

impl TreeDecorator {
    pub fn place<T: GenerationCache>(&self, context: &mut DecoratorContext<'_, T>) {
        match self {
            Self::TrunkVine(_) => TrunkVineTreeDecorator::place(context),
            Self::LeaveVine(decorator) => decorator.place(context),
            Self::PaleMoss(decorator) => decorator.place(context),
            Self::CreakingHeart(decorator) => decorator.place(context),
            Self::Cocoa(decorator) => decorator.place(context),
            Self::Beehive(decorator) => decorator.place(context),
            Self::AlterGround(decorator) => decorator.place(context),
            Self::AttachedToLeaves(decorator) => decorator.place(context),
            Self::PlaceOnGround(decorator) => decorator.place(context),
            Self::AttachedToLogs(decorator) => decorator.place(context),
            Self::ShelfMushroom(decorator) => decorator.place(context),
        }
    }
}

/// Vanilla `TreeDecorator.Context`. The positions are sorted by height.
pub struct DecoratorContext<'a, T: GenerationCache> {
    pub level: &'a mut T,
    pub block_registry: &'a dyn WorldPortalExt,
    pub random: &'a mut RandomGenerator,
    pub logs: &'a [BlockPos],
    pub leaves: &'a [BlockPos],
    pub roots: &'a [BlockPos],
    pub decorations: Vec<BlockPos>,
}

impl<'a, T: GenerationCache> DecoratorContext<'a, T> {
    pub const fn new(
        level: &'a mut T,
        block_registry: &'a dyn WorldPortalExt,
        random: &'a mut RandomGenerator,
        logs: &'a [BlockPos],
        leaves: &'a [BlockPos],
        roots: &'a [BlockPos],
    ) -> Self {
        Self {
            level,
            block_registry,
            random,
            logs,
            leaves,
            roots,
            decorations: Vec::new(),
        }
    }

    fn set_block(&mut self, pos: BlockPos, state: &'static BlockState) {
        self.decorations.push(pos);
        self.level.set_known_shape(&pos.0, state);
    }

    fn place_from(&mut self, pos: BlockPos, provider: &BlockStateProvider) {
        let state = provider.get(self.random, pos, self.level, self.block_registry);
        self.set_block(pos, state);
    }

    fn block_id(&self, pos: BlockPos) -> BlockId {
        GenerationCache::get_block_state(self.level, &pos.0).to_block_id()
    }

    fn is_air(&self, pos: BlockPos) -> bool {
        self.level.is_air(&pos.0)
    }

    /// Places a vine that hangs on the block in `direction`.
    fn place_vine(&mut self, pos: BlockPos, direction: BlockDirection) {
        let mut vine = VineLikeProperties::default(&Block::VINE);
        match direction {
            BlockDirection::North => vine.north = true,
            BlockDirection::East => vine.east = true,
            BlockDirection::South => vine.south = true,
            BlockDirection::West => vine.west = true,
            BlockDirection::Up | BlockDirection::Down => {}
        }
        self.set_block(pos, BlockState::from_id(vine.to_state_id(&Block::VINE)));
    }

    /// Vanilla `TreeFeature.getLowestTrunkOrRootOfTree`.
    fn lowest_trunk_or_root(&self) -> Vec<BlockPos> {
        match (self.roots, self.logs) {
            ([], logs) => logs.to_vec(),
            (roots @ [root, ..], logs @ [log, ..]) if root.0.y == log.0.y => [logs, roots].concat(),
            (roots, _) => roots.to_vec(),
        }
    }
}
