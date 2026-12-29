use std::sync::Arc;

use puffkin_data::{
    Block, BlockState, BlockStateId,
    biome::Biome,
    fluid::{Fluid, FluidState},
};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::{
    HeightMap,
    math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
};
use puffkin_world::{
    ProtoChunk,
    generation::{
        blender::blending_data::BlendingData, height_limit::HeightLimitView,
        proto_chunk::GenerationCache,
    },
    tick::TickPriority,
    world::{BlockAccessor, BlockFlags, WorldPortalExt},
};
use rustc_hash::FxHashMap;

use crate::block::entities::block_entity_from_nbt;
use crate::world::World;

/// Lets features and structures of the world generation build in a running world. Their changes
/// are collected, and `apply` makes them.
pub struct WorldGenerationCache {
    world: Arc<World>,
    center: ProtoChunk,
    pending: Vec<(BlockPos, BlockStateId)>,
    overlay: FxHashMap<BlockPos, BlockStateId>,
    /// The highest changed y of each changed column.
    changed_columns: FxHashMap<Vector2<i32>, i32>,
    block_entities: FxHashMap<BlockPos, NbtCompound>,
    block_ticks: Vec<(BlockPos, &'static Block, i32, TickPriority)>,
    fluid_ticks: Vec<(BlockPos, &'static Fluid, i32)>,
    /// The entities of structures and whether each is finalized.
    structure_entities: Vec<(NbtCompound, bool)>,
}

impl WorldGenerationCache {
    #[must_use]
    pub fn new(world: Arc<World>, pos: &BlockPos) -> Self {
        let generator = world.level.world_gen.load();
        let mut center = ProtoChunk::new(pos.0.x >> 4, pos.0.z >> 4, &generator);
        center.level_random = world.random().clone();
        Self {
            world,
            center,
            pending: Vec::new(),
            overlay: FxHashMap::default(),
            changed_columns: FxHashMap::default(),
            block_entities: FxHashMap::default(),
            block_ticks: Vec::new(),
            fluid_ticks: Vec::new(),
            structure_entities: Vec::new(),
        }
    }

    fn read(&self, pos: &BlockPos) -> BlockStateId {
        self.overlay
            .get(pos)
            .copied()
            .unwrap_or_else(|| self.world.get_block_state_id(pos))
    }

    pub fn apply(self) {
        self.apply_with(BlockFlags::NOTIFY_ALL);
    }

    pub fn apply_with(self, flags: BlockFlags) {
        self.apply_while(flags, || true);
    }

    pub(in crate::world) fn apply_while(self, flags: BlockFlags, current: impl Fn() -> bool) {
        for (pos, state_id) in self.pending {
            if !current() {
                return;
            }
            self.world.set_block_state(&pos, state_id, flags);
        }
        if !current() {
            return;
        }
        for nbt in self.block_entities.values() {
            if let Some(block_entity) = block_entity_from_nbt(nbt) {
                self.world.add_block_entity(block_entity);
            }
        }
        for (pos, block, delay, priority) in self.block_ticks {
            self.world.schedule_block_tick(block, pos, delay, priority);
        }
        for (pos, fluid, delay) in self.fluid_ticks {
            self.world
                .schedule_fluid_tick(fluid, pos, delay, TickPriority::Normal);
        }
        for (nbt, finalize) in self.structure_entities {
            self.world.spawn_structure_entity(nbt, finalize);
        }
    }
}

impl HeightLimitView for WorldGenerationCache {
    fn height(&self) -> u16 {
        self.world.dimension.height as u16
    }

    fn bottom_y(&self) -> i16 {
        self.world.dimension.min_y as i16
    }
}

impl BlockAccessor for WorldGenerationCache {
    fn get_block(&self, position: &BlockPos) -> &'static Block {
        Block::from_state_id(self.read(position))
    }

    fn get_block_state(&self, position: &BlockPos) -> &'static BlockState {
        BlockState::from_id(self.read(position))
    }

    fn get_block_state_id(&self, position: &BlockPos) -> BlockStateId {
        self.read(position)
    }

    fn get_block_and_state(&self, position: &BlockPos) -> (&'static Block, &'static BlockState) {
        BlockState::from_id_with_block(self.read(position))
    }
}

impl GenerationCache for WorldGenerationCache {
    fn get_center_chunk_mut(&mut self) -> &mut ProtoChunk {
        &mut self.center
    }

    fn get_sky_light_level(&self, pos: &BlockPos) -> u8 {
        self.world.get_sky_light_level(pos)
    }

    fn get_block_light_level(&self, pos: &BlockPos) -> u8 {
        self.world.get_block_light_level(pos).unwrap_or(0)
    }

    fn get_center_chunk(&self) -> &ProtoChunk {
        &self.center
    }

    fn get_chunk_mut(&mut self, _chunk_x: i32, _chunk_z: i32) -> Option<&mut ProtoChunk> {
        None
    }

    fn get_chunk(&self, _chunk_x: i32, _chunk_z: i32) -> Option<&ProtoChunk> {
        None
    }

    fn try_get_proto_chunk(&self, _chunk_x: i32, _chunk_z: i32) -> Option<&ProtoChunk> {
        None
    }

    fn get_block_state(&self, pos: &Vector3<i32>) -> BlockStateId {
        self.read(&BlockPos(*pos))
    }

    fn get_fluid_and_fluid_state(&self, position: &Vector3<i32>) -> (&'static Fluid, FluidState) {
        Fluid::fluid_state_of(self.read(&BlockPos(*position)))
    }

    fn set_known_shape(&mut self, pos: &Vector3<i32>, block_state: &BlockState) {
        let position = BlockPos(*pos);
        if self.read(&position).to_block_id() != block_state.id.to_block_id() {
            self.block_entities.remove(&position);
        }
        self.overlay.insert(position, block_state.id);
        self.pending.push((position, block_state.id));
        self.changed_columns
            .entry(Vector2::new(pos.x, pos.z))
            .and_modify(|highest| *highest = pos.y.max(*highest))
            .or_insert(pos.y);
    }

    fn add_block_entity(&mut self, pos: &Vector3<i32>, mut nbt: NbtCompound) {
        nbt.put_int("x", pos.x);
        nbt.put_int("y", pos.y);
        nbt.put_int("z", pos.z);
        self.block_entities.insert(BlockPos(*pos), nbt);
    }

    fn add_structure_entity(
        &mut self,
        _block_registry: &dyn WorldPortalExt,
        nbt: NbtCompound,
        finalize: bool,
    ) {
        self.structure_entities.push((nbt, finalize));
    }

    fn schedule_block_tick(
        &mut self,
        pos: BlockPos,
        block: &'static Block,
        delay: i32,
        priority: TickPriority,
    ) {
        self.block_ticks.push((pos, block, delay, priority));
    }

    fn schedule_fluid_tick(&mut self, pos: BlockPos, fluid: &'static Fluid, delay: i32) {
        self.fluid_ticks.push((pos, fluid, delay));
    }

    fn is_block_tick_scheduled(&self, pos: BlockPos, block: &Block) -> bool {
        self.world.is_block_tick_scheduled(&pos, block)
            || (self.block_ticks.iter()).any(|tick| tick.0 == pos && tick.1 == block)
    }

    fn top_motion_blocking_block_height_exclusive(&self, x: i32, z: i32) -> i32 {
        self.get_top_y(&HeightMap::MotionBlocking, x, z)
    }

    fn top_motion_blocking_block_no_leaves_height_exclusive(&self, x: i32, z: i32) -> i32 {
        self.get_top_y(&HeightMap::MotionBlockingNoLeaves, x, z)
    }

    fn get_top_y(&self, heightmap: &HeightMap, x: i32, z: i32) -> i32 {
        let min_y = self.world.dimension.min_y;
        let before = self.world.get_height(*heightmap, x, z).unwrap_or(min_y);
        let Some(highest) = self.changed_columns.get(&Vector2::new(x, z)) else {
            return before;
        };
        let counts = |y: &i32| {
            let state = self.read(&BlockPos::new(x, *y, z)).to_state();
            ProtoChunk::counts_for_heightmap(*heightmap, state, state.id.to_block_id())
        };
        (min_y..before.max(highest + 1))
            .rev()
            .find(counts)
            .map_or(min_y, |y| y + 1)
    }

    fn top_block_height_exclusive(&self, x: i32, z: i32) -> i32 {
        self.get_top_y(&HeightMap::WorldSurface, x, z)
    }

    fn ocean_floor_height_exclusive(&self, x: i32, z: i32) -> i32 {
        self.get_top_y(&HeightMap::OceanFloor, x, z)
    }

    fn is_air(&self, local_pos: &Vector3<i32>) -> bool {
        BlockState::from_id(self.read(&BlockPos(*local_pos))).is_air()
    }

    fn get_biome_for_terrain_gen(&self, x: i32, y: i32, z: i32) -> &'static Biome {
        self.world.get_biome(&BlockPos::new(x, y, z))
    }

    fn get_blending_data(&self, _chunk_x: i32, _chunk_z: i32) -> Option<&BlendingData> {
        None
    }
}
