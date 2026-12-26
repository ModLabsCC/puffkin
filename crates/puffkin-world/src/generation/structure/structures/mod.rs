use std::sync::{Arc, Mutex};

use puffkin_data::block_properties::{
    ChestProperties, DispenserLikeProperties, Facing, HorizontalFacing,
};
use puffkin_data::{
    Block, BlockId, BlockState, dimension::Dimension, fluid::Fluid, noise_settings::NoiseSettings,
    structures::StructureKeys,
};
use puffkin_data::{Mirror, Rotation};
use puffkin_util::HeightMap;
use puffkin_util::{
    BlockDirection,
    math::{block_box::BlockBox, position::BlockPos, vector3::Vector3},
    random::{RandomGenerator, RandomImpl, legacy_rand::LegacyRand},
};
use tracing::trace;

use crate::generation::structure::structures::stronghold::StrongholdPieceType;
use crate::generation::{
    positions::chunk_pos::{get_center_x, get_center_z, start_block_x, start_block_z},
    structure::{
        piece::StructurePieceType,
        template::{BlockPlacer, RegionPlacer, new_block_entity},
    },
};
pub use crate::world::WorldPortalExt;

pub mod buried_treasure;
pub mod desert_pyramid;
pub mod end_city;
pub mod igloo;
pub mod jigsaw;
pub mod jigsaw_placement;
pub mod jungle_temple;
pub mod mansion;
pub mod mineshaft;
pub mod nether_fortress;
pub mod nether_fossil;
pub mod ocean_monument;
pub mod ocean_ruin;
pub mod ruined_portal;
pub mod shipwreck;
pub mod stronghold;
pub mod swamp_hut;

/// Vanilla `StructurePiece.SHAPE_CHECK_BLOCKS`: they connect to the blocks around them once
/// those are complete.
const SHAPE_CHECK_BLOCKS: [BlockId; 12] = [
    BlockId::NETHER_BRICK_FENCE,
    BlockId::TORCH,
    BlockId::WALL_TORCH,
    BlockId::OAK_FENCE,
    BlockId::SPRUCE_FENCE,
    BlockId::DARK_OAK_FENCE,
    BlockId::PALE_OAK_FENCE,
    BlockId::ACACIA_FENCE,
    BlockId::BIRCH_FENCE,
    BlockId::JUNGLE_FENCE,
    BlockId::LADDER,
    BlockId::IRON_BARS,
];

pub trait BlockRandomizer {
    fn get_block(&self, rng: &mut RandomGenerator, is_border: bool) -> &BlockState;
}

/// Represents a single component of a structure (e.g., a room, a bridge).
pub trait StructurePieceBase: Send + Sync {
    fn get_structure_piece(&self) -> &StructurePiece;

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece;

    fn as_any(&self) -> &dyn std::any::Any;

    fn bounding_box(&self) -> BlockBox {
        self.get_structure_piece().bounding_box
    }

    fn translate(&mut self, x: i32, y: i32, z: i32) {
        self.get_structure_piece_mut().translate(x, y, z);
    }

    /// Vanilla `postProcess`: places what lies inside `chunk_box`, which is one chunk wide.
    fn post_process(
        &mut self,
        _level: &mut dyn BlockPlacer,
        _random: &mut RandomGenerator,
        _chunk_box: &BlockBox,
        _reference_pos: Vector3<i32>,
    ) {
    }

    #[expect(clippy::too_many_arguments)]
    fn fill_openings(
        &self,
        _start: &StructurePiece,
        _random: &mut RandomGenerator,
        _weights: &mut Vec<crate::generation::structure::structures::stronghold::PieceWeight>,
        _last_piece_type: &mut Option<StrongholdPieceType>,
        _has_portal_room: &mut bool,

        _collector: &mut StructurePiecesCollector,
        _pieces_to_process: &mut Vec<Box<dyn StructurePieceBase>>,
    ) {
    }
}

#[derive(Clone)]
pub struct StructurePiece {
    pub r#type: StructurePieceType,
    pub bounding_box: BlockBox,
    pub facing: Option<BlockDirection>,
    pub mirror: Mirror,
    pub rotation: Rotation,
    pub chain_length: u32,
    /// What this piece never replaces, vanilla `canBeReplaced`.
    pub kept_blocks: &'static [BlockId],
}

impl StructurePiece {
    #[must_use]
    pub const fn new(
        r#type: StructurePieceType,
        bounding_box: BlockBox,
        chain_length: u32,
    ) -> Self {
        Self {
            r#type,
            bounding_box,
            facing: None,
            mirror: Mirror::None,
            rotation: Rotation::None,
            chain_length,
            kept_blocks: &[],
        }
    }

    pub const fn set_facing(&mut self, facing: Option<BlockDirection>) {
        self.facing = facing;
        match facing {
            Some(BlockDirection::South) => {
                self.mirror = Mirror::LeftRight;
                self.rotation = Rotation::None;
            }
            Some(BlockDirection::West) => {
                self.mirror = Mirror::LeftRight;
                self.rotation = Rotation::Clockwise90;
            }
            Some(BlockDirection::East) => {
                self.mirror = Mirror::None;
                self.rotation = Rotation::Clockwise90;
            }
            _ => {
                self.mirror = Mirror::None;
                self.rotation = Rotation::None;
            }
        }
    }

    pub(crate) const fn offset_pos(&self, x: i32, y: i32, z: i32) -> Vector3<i32> {
        Vector3::new(
            self.apply_x_transform(x, z),
            self.apply_y_transform(y),
            self.apply_z_transform(x, z),
        )
    }

    const fn apply_x_transform(&self, x: i32, z: i32) -> i32 {
        match self.facing {
            Some(BlockDirection::North | BlockDirection::South) => self.bounding_box.min.x + x,
            Some(BlockDirection::West) => self.bounding_box.max.x - z,
            Some(BlockDirection::East) => self.bounding_box.min.x + z,
            _ => x,
        }
    }

    const fn apply_y_transform(&self, y: i32) -> i32 {
        match self.facing {
            None => y,
            Some(_) => y + self.bounding_box.min.y,
        }
    }

    const fn apply_z_transform(&self, x: i32, z: i32) -> i32 {
        match self.facing {
            Some(BlockDirection::North) => self.bounding_box.max.z - z,
            Some(BlockDirection::South) => self.bounding_box.min.z + z,
            Some(BlockDirection::West | BlockDirection::East) => self.bounding_box.min.z + x,
            _ => z,
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn fill_outline_random(
        &self,
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
        randomizer: &impl BlockRandomizer,
        level: &mut dyn BlockPlacer,
        cant_replace_air: bool,
        rng: &mut RandomGenerator,
        box_limit: &BlockBox,
    ) {
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                for z in min_z..=max_z {
                    if cant_replace_air && self.get_block_at(level, x, y, z, box_limit).is_air() {
                        continue;
                    }
                    let is_border = x == min_x
                        || x == max_x
                        || y == min_y
                        || y == max_y
                        || z == min_z
                        || z == max_z;
                    let state = randomizer.get_block(rng, is_border);
                    self.add_block(level, state, x, y, z, box_limit);
                }
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn fill_with_outline(
        &self,
        level: &mut dyn BlockPlacer,
        box_limit: &BlockBox,
        cant_replace_air: bool,
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
        outline: &BlockState,
        inside: &BlockState,
    ) {
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                for z in min_z..=max_z {
                    if cant_replace_air && self.get_block_at(level, x, y, z, box_limit).is_air() {
                        continue;
                    }
                    let is_border = x == min_x
                        || x == max_x
                        || y == min_y
                        || y == max_y
                        || z == min_z
                        || z == max_z;

                    let block = if is_border { outline } else { inside };
                    self.add_block(level, block, x, y, z, box_limit);
                }
            }
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn fill_with_outline_under_sea_level(
        &self,
        level: &mut dyn BlockPlacer,
        box_limit: &BlockBox,
        rng: &mut RandomGenerator,
        block_chance: f32,
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
        outline: &BlockState,
        inside: &BlockState,
        cant_replace_air: bool,
        has_to_be_inside: bool,
    ) {
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                for z in min_z..=max_z {
                    // 1. Random Threshold Check
                    if rng.next_f32() > block_chance {
                        continue;
                    }

                    // 2. Air Replacement Check
                    if cant_replace_air && self.get_block_at(level, x, y, z, box_limit).is_air() {
                        continue;
                    }

                    if has_to_be_inside && !self.is_interior(level, x, y, z, box_limit) {
                        continue;
                    }

                    let is_border = x == min_x
                        || x == max_x
                        || y == min_y
                        || y == max_y
                        || z == min_z
                        || z == max_z;

                    let state = if is_border { outline } else { inside };
                    self.add_block(level, state, x, y, z, box_limit);
                }
            }
        }
    }

    /// Fills a solid cuboid.
    #[expect(clippy::too_many_arguments)]
    pub fn fill(
        &self,
        level: &mut dyn BlockPlacer,
        box_limit: &BlockBox,
        min_x: i32,
        min_y: i32,
        min_z: i32,
        max_x: i32,
        max_y: i32,
        max_z: i32,
        state: &BlockState,
    ) {
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                for z in min_z..=max_z {
                    self.add_block(level, state, x, y, z, box_limit);
                }
            }
        }
    }

    fn is_replaceable_by_structures(state: &BlockState, block: &Block) -> bool {
        state.is_air()
            || state.is_liquid_block()
            || block == &Block::GLOW_LICHEN
            || block == &Block::SEAGRASS
            || block == &Block::TALL_SEAGRASS
    }

    /// Fills downwards while the column stays structure-replaceable.
    pub fn fill_downwards(
        &self,
        level: &mut dyn BlockPlacer,
        state: &BlockState,
        x: i32,
        y: i32,
        z: i32,
        box_limit: &BlockBox,
    ) {
        let world_pos = self.offset_pos(x, y, z);
        if !box_limit.contains_pos(&world_pos) {
            return;
        }

        let min_fill_y = level.min_y() + 1;
        let mut current_y = world_pos.y;

        while current_y > min_fill_y {
            let block_pos = Vector3::new(world_pos.x, current_y, world_pos.z);
            let current_state = level.get_block_state(&block_pos);
            if !Self::is_replaceable_by_structures(
                current_state.to_state(),
                current_state.to_block(),
            ) {
                break;
            }

            level.set_block_state(&Vector3::new(world_pos.x, current_y, world_pos.z), state);
            current_y -= 1;
        }
    }

    /// Whether the block above is covered, seen from the ocean floor.
    #[must_use]
    pub fn is_interior(
        &self,
        level: &dyn BlockPlacer,
        x: i32,
        y: i32,
        z: i32,
        box_limit: &BlockBox,
    ) -> bool {
        let block_pos = self.offset_pos(x, y + 1, z);

        if !box_limit.contains_pos(&block_pos) {
            return false;
        }

        block_pos.y < level.get_height(HeightMap::OceanFloorWg, block_pos.x, block_pos.z)
    }

    #[must_use]
    pub fn get_block_at(
        &self,
        level: &dyn BlockPlacer,
        x: i32,
        y: i32,
        z: i32,
        box_limit: &BlockBox,
    ) -> &BlockState {
        let block_pos = self.offset_pos(x, y, z);

        if !box_limit.contains_pos(&block_pos) {
            trace!("Structure out of bounds");
            return Block::AIR.default_state;
        }

        level.get_block_state(&block_pos).to_state()
    }

    pub fn add_block(
        &self,
        level: &mut dyn BlockPlacer,
        block: &BlockState,
        x: i32,
        y: i32,
        z: i32,
        box_limit: &BlockBox,
    ) {
        let block_pos = self.offset_pos(x, y, z);

        // Bounds and logic checks
        if !box_limit.contains_pos(&block_pos) {
            trace!("Structure out of bounds");
            return;
        }

        if !self.kept_blocks.is_empty()
            && (self.kept_blocks).contains(&level.get_block_state(&block_pos).to_block_id())
        {
            return;
        }

        let block = block.mirror(self.mirror).rotate(self.rotation);
        level.set_block_state(&block_pos, block);
        let fluid = Fluid::of_block_state(block.id);
        if fluid.id != Fluid::EMPTY.id {
            level.schedule_fluid_tick(BlockPos(block_pos), fluid, 0);
        }
        if SHAPE_CHECK_BLOCKS.contains(&block.id.to_block_id()) {
            level.mark_for_post_processing(BlockPos(block_pos));
        }
    }

    #[inline]
    #[expect(clippy::too_many_arguments)]
    pub fn maybe_generate_block(
        &self,
        level: &mut dyn BlockPlacer,
        box_limit: &BlockBox,
        random: &mut impl RandomImpl,
        threshold: f32,
        x: i32,
        y: i32,
        z: i32,
        block: &BlockState,
    ) {
        if random.next_f32() < threshold {
            self.add_block(level, block, x, y, z, box_limit);
        }
    }

    /// Reorients a chest block state based on solid render neighbors, matching vanilla `StructurePiece.reorient`.
    #[must_use]
    pub fn reorient(
        pos: &Vector3<i32>,
        block_state: &'static BlockState,
        mut get_block_state: impl FnMut(&Vector3<i32>) -> puffkin_data::BlockStateId,
    ) -> &'static BlockState {
        let mut solid_neighbor: Option<HorizontalFacing> = None;

        let horizontal = [
            HorizontalFacing::North,
            HorizontalFacing::East,
            HorizontalFacing::South,
            HorizontalFacing::West,
        ];

        let offset = |facing: HorizontalFacing| match facing {
            HorizontalFacing::North => Vector3::new(0, 0, -1),
            HorizontalFacing::South => Vector3::new(0, 0, 1),
            HorizontalFacing::West => Vector3::new(-1, 0, 0),
            HorizontalFacing::East => Vector3::new(1, 0, 0),
        };

        let opposite = |facing: HorizontalFacing| match facing {
            HorizontalFacing::North => HorizontalFacing::South,
            HorizontalFacing::South => HorizontalFacing::North,
            HorizontalFacing::West => HorizontalFacing::East,
            HorizontalFacing::East => HorizontalFacing::West,
        };

        let clockwise = |facing: HorizontalFacing| match facing {
            HorizontalFacing::North => HorizontalFacing::East,
            HorizontalFacing::East => HorizontalFacing::South,
            HorizontalFacing::South => HorizontalFacing::West,
            HorizontalFacing::West => HorizontalFacing::North,
        };

        for direction in horizontal {
            let relative_pos = *pos + offset(direction);
            let state = get_block_state(&relative_pos).to_state();
            if state.id.to_block_id() == BlockId::CHEST {
                return block_state;
            }

            if state.is_solid_render() {
                if solid_neighbor.is_some() {
                    solid_neighbor = None;
                    break;
                }
                solid_neighbor = Some(direction);
            }
        }

        let mut props = ChestProperties::from_state_id(block_state.id);

        if let Some(solid_dir) = solid_neighbor {
            props.facing = opposite(solid_dir);
            return BlockState::from_id(props.to_state_id(&Block::CHEST));
        }

        let mut lock_dir = props.facing;

        let mut relative_pos = *pos + offset(lock_dir);
        if get_block_state(&relative_pos).to_state().is_solid_render() {
            lock_dir = opposite(lock_dir);
            relative_pos = *pos + offset(lock_dir);
        }

        if get_block_state(&relative_pos).to_state().is_solid_render() {
            lock_dir = clockwise(lock_dir);
            relative_pos = *pos + offset(lock_dir);
        }

        if get_block_state(&relative_pos).to_state().is_solid_render() {
            lock_dir = opposite(lock_dir);
        }

        props.facing = lock_dir;
        BlockState::from_id(props.to_state_id(&Block::CHEST))
    }

    /// Places a chest at local coordinates. Returns whether it did, like vanilla `createChest`.
    #[expect(clippy::too_many_arguments)]
    pub fn add_chest(
        &self,
        level: &mut dyn BlockPlacer,
        bb: &BlockBox,
        random: &mut RandomGenerator,
        x: i32,
        y: i32,
        z: i32,
        loot_table: &str,
    ) -> bool {
        Self::create_chest_at(level, bb, random, self.offset_pos(x, y, z), loot_table)
    }

    /// Places a chest at a position in the world, turned away from walls.
    pub fn create_chest_at(
        level: &mut dyn BlockPlacer,
        bb: &BlockBox,
        random: &mut RandomGenerator,
        pos: Vector3<i32>,
        loot_table: &str,
    ) -> bool {
        if !bb.contains_pos(&pos) || level.get_block_state(&pos).to_block_id() == BlockId::CHEST {
            return false;
        }

        let state = Self::reorient(&pos, Block::CHEST.default_state, |pos| {
            level.get_block_state(pos)
        });
        level.set_block_state(&pos, state);
        set_loot_table(level, pos, &Block::CHEST, loot_table, random);
        true
    }

    /// Vanilla `createDispenser`.
    #[expect(clippy::too_many_arguments)]
    pub fn add_dispenser(
        &self,
        level: &mut dyn BlockPlacer,
        bb: &BlockBox,
        random: &mut RandomGenerator,
        x: i32,
        y: i32,
        z: i32,
        facing: Facing,
        loot_table: &str,
    ) -> bool {
        let pos = self.offset_pos(x, y, z);
        if !bb.contains_pos(&pos) || level.get_block_state(&pos).to_block_id() == BlockId::DISPENSER
        {
            return false;
        }

        let mut props = DispenserLikeProperties::default(&Block::DISPENSER);
        props.facing = facing;
        let state = BlockState::from_id(props.to_state_id(&Block::DISPENSER));
        self.add_block(level, state, x, y, z, bb);
        set_loot_table(level, pos, &Block::DISPENSER, loot_table, random);
        true
    }
}

fn set_loot_table(
    level: &mut dyn BlockPlacer,
    pos: Vector3<i32>,
    block: &Block,
    loot_table: &str,
    random: &mut RandomGenerator,
) {
    if let Some(mut nbt) = new_block_entity(pos, block) {
        nbt.put_string("LootTable", loot_table.to_string());
        nbt.put_long("LootTableSeed", random.next_i64());
        level.add_block_entity(nbt);
    }
}

impl StructurePieceBase for StructurePiece {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn translate(&mut self, x: i32, y: i32, z: i32) {
        self.bounding_box.move_pos(x, y, z);
    }

    fn get_structure_piece(&self) -> &StructurePiece {
        self
    }

    fn get_structure_piece_mut(&mut self) -> &mut StructurePiece {
        self
    }
}

/// Holds all the pieces that make up a generated structure instance.
#[derive(Default)]
pub struct StructurePiecesCollector {
    pub pieces: Vec<Box<dyn StructurePieceBase>>,
    cached_box: Option<BlockBox>,
}

impl StructurePiecesCollector {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pieces: Vec::new(),
            cached_box: None,
        }
    }

    pub fn add_piece(&mut self, piece: Box<dyn StructurePieceBase>) {
        self.pieces.push(piece);
        self.cached_box = None;
    }

    #[must_use]
    pub fn get_intersecting(&self, box_to_check: &BlockBox) -> Option<&dyn StructurePieceBase> {
        self.pieces
            .iter()
            .find(|piece| {
                piece
                    .get_structure_piece()
                    .bounding_box
                    .intersects(box_to_check)
            })
            .map(|v| v.as_ref() as &dyn StructurePieceBase)
    }

    /// Iterates over all pieces and generates them if they intersect the current chunk.
    pub fn generate_in_chunk(
        &mut self,
        cache: &mut impl crate::generation::proto_chunk::GenerationCache,
        block_registry: &dyn WorldPortalExt,
        random: &mut RandomGenerator,
    ) {
        let chunk = cache.get_center_chunk();
        let chunk_x = start_block_x(chunk.x);
        let chunk_z = start_block_z(chunk.z);
        let chunk_box = BlockBox::new(
            chunk_x,
            chunk.bottom_y() as i32 + 1,
            chunk_z,
            chunk_x + 15,
            chunk.bottom_y() as i32 + chunk.height() as i32 - 1,
            chunk_z + 15,
        );
        let mut region = RegionPlacer {
            chunk: cache,
            block_registry,
        };
        self.place_in_chunk(&mut region, random, &chunk_box);
    }

    /// Vanilla `StructureStart.placeInChunk`.
    pub fn place_in_chunk(
        &mut self,
        level: &mut dyn BlockPlacer,
        random: &mut RandomGenerator,
        chunk_box: &BlockBox,
    ) {
        let Some(reference_pos) = self.reference_pos() else {
            return;
        };
        for piece in &mut self.pieces {
            if piece.bounding_box().intersects(chunk_box) {
                piece.post_process(level, random, chunk_box, reference_pos);
            }
        }
    }

    /// Where position predicates of the structure's processors measure their distances from.
    #[must_use]
    pub fn reference_pos(&self) -> Option<Vector3<i32>> {
        let bounds = self.pieces.first()?.bounding_box();
        let center = bounds.get_center();
        Some(Vector3::new(center.x, bounds.min.y, center.z))
    }

    pub fn shift(&mut self, y_offset: i32) {
        for piece in &mut self.pieces {
            piece.translate(0, y_offset, 0);
        }
        self.cached_box = None;
    }

    /// Calculates a random vertical position and shifts the structure to fit.
    /// Matches 'shiftInto(int topY, int bottomY, Random random, int topPenalty)'
    pub fn shift_into(
        &mut self,
        top_y: i32,
        bottom_y: i32,
        random: &mut RandomGenerator,
        top_penalty: i32,
    ) -> i32 {
        let i = top_y - top_penalty;
        let bounding_box = self.get_bounding_box();

        let mut j = (bounding_box.max.y - bounding_box.min.y + 1) + bottom_y + 1;

        if j < i {
            j += random.next_bounded_i32(i - j);
        }

        let k = j - bounding_box.max.y;

        self.shift(k);

        k
    }

    pub fn move_inside_heights(
        &mut self,
        random: &mut RandomGenerator,
        lowest_allowed: i32,
        highest_allowed: i32,
    ) {
        let bounding_box = self.get_bounding_box();
        let y_span = bounding_box.max.y - bounding_box.min.y + 1;
        let height_span = highest_allowed - lowest_allowed + 1 - y_span;
        let y0_pos = if height_span > 1 {
            lowest_allowed + random.next_bounded_i32(height_span)
        } else {
            lowest_allowed
        };
        let dy = y0_pos - bounding_box.min.y;
        self.shift(dy);
    }

    pub fn get_bounding_box(&mut self) -> BlockBox {
        if let Some(bbox) = self.cached_box {
            return bbox;
        }

        let bbox = BlockBox::encompass_all(self.pieces.iter().map(|p| p.bounding_box()))
            .unwrap_or_else(|| BlockBox::new(0, 0, 0, 0, 0, 0));

        self.cached_box = Some(bbox);
        bbox
    }

    #[must_use]
    pub fn get_adjusted_bounding_box(
        &mut self,
        key: &puffkin_data::structures::StructureKeys,
    ) -> BlockBox {
        let bb = self.get_bounding_box();
        let structure = puffkin_data::structures::Structure::get(key);
        if structure.terrain_adaptation == puffkin_data::structures::TerrainAdaptation::None {
            bb
        } else {
            bb.expand(12, 12, 12)
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    pub fn clear(&mut self) {
        self.pieces.clear();
    }
}

#[derive(Clone)]
pub struct StructurePosition {
    pub start_pos: BlockPos,
    pub collector: Arc<Mutex<StructurePiecesCollector>>,
}

impl StructurePosition {
    #[must_use]
    pub fn get_bounding_box(&self) -> BlockBox {
        self.collector
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_bounding_box()
    }

    #[must_use]
    pub fn get_adjusted_bounding_box(
        &self,
        key: &puffkin_data::structures::StructureKeys,
    ) -> BlockBox {
        self.collector
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_adjusted_bounding_box(key)
    }
}

pub trait StructureGenerator {
    fn get_structure_position(
        &self,
        context: StructureGeneratorContext<'_>,
    ) -> Option<StructurePosition>;
}

/// Vanilla `getFirstFreeHeight`, for columns whose chunk isn't generated yet.
pub trait HeightSampler {
    /// For the heightmap `WORLD_SURFACE_WG`.
    fn estimate_height(&mut self, block_x: i32, block_z: i32) -> i32;

    /// For the heightmap `OCEAN_FLOOR_WG`.
    fn estimate_ocean_floor_height(&mut self, block_x: i32, block_z: i32) -> i32 {
        self.estimate_height(block_x, block_z)
    }

    fn sample_column_block(
        &mut self,
        _block_x: i32,
        _block_z: i32,
        _y: i32,
    ) -> Option<&'static puffkin_data::BlockState> {
        None
    }
}

impl HeightSampler
    for crate::generation::noise::router::surface_height_sampler::SurfaceHeightEstimateSampler<'_>
{
    fn estimate_height(&mut self, block_x: i32, block_z: i32) -> i32 {
        self.estimate_height(block_x, block_z)
    }
}

pub struct StructureGeneratorContext<'a> {
    pub seed: i64,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub random: RandomGenerator,
    pub sea_level: i32,
    pub min_y: i32,
    pub height: u16,
    pub height_sampler: Option<&'a mut dyn HeightSampler>,
    pub structure_key: Option<StructureKeys>,
}

impl<'a> StructureGeneratorContext<'a> {
    #[must_use]
    pub fn new(
        seed: i64,
        chunk_x: i32,
        chunk_z: i32,
        settings: &NoiseSettings,
        dimension: &Dimension,
        height_sampler: Option<&'a mut dyn HeightSampler>,
    ) -> Self {
        Self {
            seed,
            chunk_x,
            chunk_z,
            random: create_chunk_random(seed, chunk_x, chunk_z),
            sea_level: settings.sea_level,
            min_y: i32::from(settings.shape.min_y).max(dimension.min_y),
            height: settings.shape.height.min(dimension.height as u16),
            height_sampler,
            structure_key: None,
        }
    }

    #[must_use]
    pub const fn with_key(mut self, key: StructureKeys) -> Self {
        self.structure_key = Some(key);
        self
    }

    /// Without a sampler the terrain ends at the sea level.
    fn first_occupied_height(&mut self, x: i32, z: i32, heightmap: HeightMap) -> i32 {
        let first_free = match (self.height_sampler.as_deref_mut(), heightmap) {
            (Some(sampler), HeightMap::OceanFloor | HeightMap::OceanFloorWg) => {
                sampler.estimate_ocean_floor_height(x, z)
            }
            (Some(sampler), _) => sampler.estimate_height(x, z),
            (None, _) => self
                .sea_level
                .clamp(self.min_y, self.min_y + i32::from(self.height)),
        };
        first_free - 1
    }

    /// The position of vanilla's `onTopOfChunkCenter`, which decides about the biome.
    pub fn on_top_of_chunk_center(&mut self, heightmap: HeightMap) -> BlockPos {
        let x = get_center_x(self.chunk_x);
        let z = get_center_z(self.chunk_z);
        BlockPos::new(x, self.first_occupied_height(x, z, heightmap), z)
    }

    fn corner_heights(&mut self, min_x: i32, size_x: i32, min_z: i32, size_z: i32) -> [i32; 4] {
        [
            (min_x, min_z),
            (min_x, min_z + size_z),
            (min_x + size_x, min_z),
            (min_x + size_x, min_z + size_z),
        ]
        .map(|(x, z)| self.first_occupied_height(x, z, HeightMap::WorldSurfaceWg))
    }

    pub fn mean_first_occupied_height(
        &mut self,
        min_x: i32,
        size_x: i32,
        min_z: i32,
        size_z: i32,
    ) -> i32 {
        let corners = self.corner_heights(min_x, size_x, min_z, size_z);
        corners.iter().sum::<i32>() / corners.len() as i32
    }

    pub fn lowest_y(&mut self, min_x: i32, min_z: i32, size_x: i32, size_z: i32) -> i32 {
        let [a, b, c, d] = self.corner_heights(min_x, size_x, min_z, size_z);
        a.min(b).min(c).min(d)
    }

    pub fn lowest_y_in_5_by_5_box(&mut self, x: i32, z: i32, rotation: Rotation) -> BlockPos {
        let (offset_x, offset_z) = match rotation {
            Rotation::None => (5, 5),
            Rotation::Clockwise90 => (-5, 5),
            Rotation::Rotate180 => (-5, -5),
            Rotation::CounterClockwise90 => (5, -5),
        };
        BlockPos::new(x, self.lowest_y(x, z, offset_x, offset_z), z)
    }

    /// The start position of vanilla's `SinglePieceStructure`.
    pub fn single_piece_start(&mut self, width: i32, depth: i32) -> Option<BlockPos> {
        let (x, z) = (start_block_x(self.chunk_x), start_block_z(self.chunk_z));
        (self.lowest_y(x, z, width, depth) >= self.sea_level)
            .then(|| self.on_top_of_chunk_center(HeightMap::WorldSurfaceWg))
    }
}

#[must_use]
pub fn create_chunk_random(seed: i64, chunk_x: i32, chunk_z: i32) -> RandomGenerator {
    let mut seeder = LegacyRand::from_seed(seed as u64);
    let x_multiplier = seeder.next_i64();
    let z_multiplier = seeder.next_i64();
    let structure_seed = (i64::from(chunk_x).wrapping_mul(x_multiplier))
        ^ (i64::from(chunk_z).wrapping_mul(z_multiplier))
        ^ seed;
    RandomGenerator::Legacy(LegacyRand::from_seed(structure_seed as u64))
}

pub enum StructureInstance {
    /// This chunk is the "owner" of the structure.
    Start(StructurePosition),
    /// This chunk just contains a piece of a structure starting elsewhere.
    /// Stores the `BlockPos` of the 'Start' so you can look it up.
    Reference(Arc<Mutex<StructurePiecesCollector>>),
}

#[cfg(test)]
mod structure_random_tests {
    use super::*;

    #[test]
    fn large_feature_seed_matches_java_random() {
        let mut random = create_chunk_random(123_456_789, -37, 84);
        assert_eq!(
            [
                random.next_i32(),
                random.next_i32(),
                random.next_i32(),
                random.next_i32(),
                random.next_i32(),
            ],
            [
                -2_113_851_872,
                -821_770_162,
                381_681_559,
                -196_012_664,
                372_718_864
            ]
        );
    }
}
