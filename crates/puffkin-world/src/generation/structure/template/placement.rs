//! Vanilla `StructureTemplate.placeInWorld` and what belongs to it.

use puffkin_data::chunk::Biome;
use puffkin_data::fluid::Fluid;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{
    Block, BlockDirection, BlockState, BlockStateId, Mirror, Rotation,
    block_properties::{
        BLOCK_ENTITY_TYPES, SlabType, WhiteWoolSlabLikeProperties as SlabProperties,
    },
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::{
    HeightMap,
    math::{position::BlockPos, vector3::Vector3, wrap_degrees},
    random::{RandomGenerator, RandomImpl},
};
use rustc_hash::{FxHashMap, FxHashSet};

use super::processor::{ProcessedBlock, ProcessorContext, StructureProcessor};
use super::{StructurePlaceSettings, StructureTemplate};
use crate::generation::block_shape::{
    BlockShape, update_from_neighbour_shapes, update_shape_at_edge,
};
use crate::generation::proto_chunk::GenerationCache;
use crate::generation::structure::structures::jigsaw::PoolFeature;
use crate::world::WorldPortalExt;

/// Where a template is placed: chunks that are being generated or a running world.
pub trait BlockPlacer {
    fn get_block_state(&self, pos: &Vector3<i32>) -> BlockStateId;
    fn set_block_state(&mut self, pos: &Vector3<i32>, state: &BlockState);
    /// See [`GenerationCache::set_known_shape`].
    fn set_known_shape(&mut self, pos: &Vector3<i32>, state: &BlockState);
    fn mark_for_post_processing(&mut self, pos: BlockPos);
    /// Replaces the block entity at the position in the NBT.
    fn add_block_entity(&mut self, nbt: NbtCompound);
    /// With `finalize` a mob gets the equipment and variant of a naturally spawned one.
    fn add_entity(&mut self, nbt: NbtCompound, finalize: bool);
    /// The first free y above the heightmap column, like vanilla `LevelReader.getHeight`.
    fn get_height(&self, heightmap: HeightMap, x: i32, z: i32) -> i32;
    fn get_biome(&self, pos: &Vector3<i32>) -> &'static Biome;
    fn world_seed(&self) -> i64;
    fn min_y(&self) -> i32;
    fn max_y(&self) -> i32;
    fn sea_level(&self) -> i32;
    /// Vanilla `WorldGenLevel.getRandom`, which is not the random source of a structure.
    fn level_random(&mut self) -> &mut RandomGenerator;
    fn schedule_fluid_tick(&mut self, pos: BlockPos, fluid: &'static Fluid, delay: i32);
    fn place_feature(
        &mut self,
        feature: PoolFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool;
    /// Lets the placed blocks and the ones around them adapt to each other.
    fn update_shapes(&mut self, placed: &[BlockPos]);
}

/// Places blocks into the chunks around the one that is being decorated.
pub struct RegionPlacer<'a, T> {
    pub chunk: &'a mut T,
    pub block_registry: &'a dyn WorldPortalExt,
}

impl<T: GenerationCache> BlockPlacer for RegionPlacer<'_, T> {
    fn get_block_state(&self, pos: &Vector3<i32>) -> BlockStateId {
        GenerationCache::get_block_state(self.chunk, pos)
    }

    fn set_block_state(&mut self, pos: &Vector3<i32>, state: &BlockState) {
        self.chunk.set_block_state(pos, state);
    }

    fn set_known_shape(&mut self, pos: &Vector3<i32>, state: &BlockState) {
        self.chunk.set_known_shape(pos, state);
    }

    fn mark_for_post_processing(&mut self, pos: BlockPos) {
        self.chunk.mark_for_post_processing(pos);
    }

    fn add_block_entity(&mut self, nbt: NbtCompound) {
        if let (Some(x), Some(y), Some(z)) = (nbt.get_int("x"), nbt.get_int("y"), nbt.get_int("z"))
        {
            self.chunk.add_block_entity(&Vector3::new(x, y, z), nbt);
        }
    }

    fn add_entity(&mut self, nbt: NbtCompound, finalize: bool) {
        let chunk = self.chunk.get_center_chunk_mut();
        if finalize {
            chunk.add_structure_entity(nbt);
        } else {
            chunk.add_template_entity(nbt, finalize);
        }
    }

    fn get_height(&self, heightmap: HeightMap, x: i32, z: i32) -> i32 {
        self.chunk.get_top_y(&heightmap, x, z)
    }

    fn get_biome(&self, pos: &Vector3<i32>) -> &'static Biome {
        self.chunk.get_biome_for_terrain_gen(pos.x, pos.y, pos.z)
    }

    fn world_seed(&self) -> i64 {
        self.chunk.get_center_chunk().world_seed as i64
    }

    fn min_y(&self) -> i32 {
        i32::from(self.chunk.bottom_y())
    }

    fn max_y(&self) -> i32 {
        self.min_y() + i32::from(self.chunk.height()) - 1
    }

    fn sea_level(&self) -> i32 {
        self.chunk.get_sea_level()
    }

    fn level_random(&mut self) -> &mut RandomGenerator {
        self.chunk.level_random()
    }

    fn schedule_fluid_tick(&mut self, pos: BlockPos, fluid: &'static Fluid, delay: i32) {
        self.chunk.schedule_fluid_tick(pos, fluid, delay);
    }

    fn place_feature(
        &mut self,
        feature: PoolFeature,
        random: &mut RandomGenerator,
        pos: BlockPos,
    ) -> bool {
        feature.place(self.chunk, self.block_registry, random, pos)
    }

    fn update_shapes(&mut self, placed: &[BlockPos]) {
        let Some(mut shape) = BlockShape::around(placed.iter()) else {
            return;
        };
        for pos in placed {
            shape.fill(*pos);
        }
        update_shape_at_edge(self.chunk, self.block_registry, &shape);
        for pos in placed {
            let state = GenerationCache::get_block_state(self.chunk, &pos.0);
            let new_state =
                update_from_neighbour_shapes(self.chunk, self.block_registry, state, *pos);
            if new_state != state {
                self.chunk.set_known_shape(&pos.0, new_state.to_state());
            }
        }
    }
}

impl StructureTemplate {
    /// Vanilla `StructureTemplate.placeInWorld`. Position predicates of the processors measure
    /// their distances from `reference_pos`.
    pub fn place_in_world(
        &self,
        level: &mut dyn BlockPlacer,
        position: Vector3<i32>,
        reference_pos: Vector3<i32>,
        settings: &StructurePlaceSettings,
        random: &mut RandomGenerator,
    ) -> bool {
        if self.palettes().is_empty()
            || (self.blocks.is_empty() && (settings.ignore_entities || self.entities.is_empty()))
            || self.size.x < 1
            || self.size.y < 1
            || self.size.z < 1
        {
            return false;
        }

        let blocks = self.process_block_infos(level, position, reference_pos, settings, random);
        let mut transformed = FxHashMap::default();
        let mut placed = Vec::with_capacity(blocks.len());
        let mut to_fill = Vec::new();
        let mut locked_fluids = FxHashSet::default();
        for ProcessedBlock { pos, state, nbt } in blocks {
            if settings
                .bounding_box
                .is_some_and(|bounds| !bounds.contains_pos(&pos))
            {
                continue;
            }
            let had_source = settings.apply_waterlogging.then(|| source_at(level, pos));
            let state = *transformed.entry(state).or_insert_with(|| {
                BlockState::from_id(
                    state
                        .mirror(settings.mirror)
                        .id
                        .rotate(settings.rotation)
                        .id,
                )
            });
            if settings.known_shape {
                level.set_known_shape(&pos, state);
            } else {
                level.set_block_state(&pos, state);
            }
            placed.push(BlockPos(pos));
            place_block_entity(level, pos, state.id.to_block(), nbt, random);

            let Some(had_source) = had_source else {
                continue;
            };
            if Fluid::fluid_state_of(state.id).1.is_source {
                locked_fluids.insert(pos);
            } else if state.set_waterlogged(true).is_some() {
                if let Some(fluid) = had_source {
                    place_liquid(level, pos, fluid);
                } else {
                    to_fill.push(pos);
                }
            }
        }
        fill_from_neighbors(level, to_fill, &locked_fluids);

        if !settings.known_shape {
            level.update_shapes(&placed);
        }
        if !settings.ignore_entities {
            self.place_entities(level, position, settings);
        }
        true
    }

    /// Vanilla `StructureTemplate.processBlockInfos`.
    fn process_block_infos(
        &self,
        level: &dyn BlockPlacer,
        position: Vector3<i32>,
        reference_pos: Vector3<i32>,
        settings: &StructurePlaceSettings,
        random: &mut RandomGenerator,
    ) -> Vec<ProcessedBlock> {
        let palette = settings.random_palette(self.palettes().len(), position, random);
        let (palette_blocks, states) = self.palette_blocks(palette);
        let mut context = ProcessorContext {
            level,
            reference_pos,
            random: settings.shares_random.then_some(random),
        };
        let needs_all_blocks = settings
            .processors
            .iter()
            .any(StructureProcessor::evaluates_entire_piece_state);

        let mut template_positions = Vec::new();
        let mut blocks = Vec::new();
        for block in palette_blocks.iter() {
            let pos = Self::calculate_relative_position(settings, block.pos) + position;
            if !needs_all_blocks
                && settings
                    .bounding_box
                    .is_some_and(|bounds| !bounds.contains_pos(&pos))
            {
                continue;
            }
            let processed = settings.processors.iter().try_fold(
                ProcessedBlock {
                    pos,
                    state: states[block.state as usize],
                    nbt: block.nbt.clone(),
                },
                |processed, processor| processor.process_block(&mut context, block.pos, processed),
            );
            if let Some(processed) = processed {
                blocks.push(processed);
                template_positions.push(block.pos);
            }
        }
        for processor in &settings.processors {
            processor.finalize_processing(&mut context, position, &template_positions, &mut blocks);
        }
        blocks
    }

    /// Vanilla `StructureTemplate.placeEntities`.
    fn place_entities(
        &self,
        level: &mut dyn BlockPlacer,
        position: Vector3<i32>,
        settings: &StructurePlaceSettings,
    ) {
        for entity in &self.entities {
            let block_pos =
                Self::calculate_relative_position(settings, entity.block_pos) + position;
            if settings
                .bounding_box
                .is_some_and(|bounds| !bounds.contains_pos(&block_pos))
            {
                continue;
            }
            let pos = Self::transform_vec3(
                entity.pos,
                settings.mirror,
                settings.rotation,
                settings.rotation_pivot,
            ) + position.to_f64();
            let mut nbt = entity.nbt.clone();
            nbt.put_list("Pos", vec![pos.x.into(), pos.y.into(), pos.z.into()]);
            nbt.child_tags.remove("UUID");
            if nbt.child_tags.contains_key("block_pos") {
                nbt.put(
                    "block_pos",
                    NbtTag::IntArray(vec![block_pos.x, block_pos.y, block_pos.z]),
                );
            }
            if let Some([yaw, pitch]) = nbt.get_list("Rotation") {
                let yaw = yaw.extract_float().unwrap_or_default();
                let pitch = pitch.extract_float().unwrap_or_default();
                let yaw = transform_yaw(yaw, settings.mirror, settings.rotation);
                nbt.put_list("Rotation", vec![yaw.into(), pitch.into()]);
            }
            level.add_entity(nbt, settings.finalize_entities);
        }
    }
}

/// Vanilla `entity.rotate(rotation) + entity.mirror(mirror) - entity.getYRot()`.
fn transform_yaw(yaw: f32, mirror: Mirror, rotation: Rotation) -> f32 {
    let angle = wrap_degrees(yaw);
    let rotated = match rotation {
        Rotation::None => angle,
        Rotation::Clockwise90 => angle + 90.0,
        Rotation::Rotate180 => angle + 180.0,
        Rotation::CounterClockwise90 => angle + 270.0,
    };
    let mirrored = match mirror {
        Mirror::None => angle,
        Mirror::LeftRight => 180.0 - angle,
        Mirror::FrontBack => -angle,
    };
    rotated + mirrored - yaw
}

/// Places the block entity a block has, with the data of the template if there is any.
fn place_block_entity(
    level: &mut dyn BlockPlacer,
    pos: Vector3<i32>,
    block: &Block,
    nbt: Option<NbtCompound>,
    random: &mut RandomGenerator,
) {
    let Some(mut placed) = new_block_entity(pos, block) else {
        return;
    };
    if let Some(nbt) = nbt {
        let position_or_id = ["id", "x", "y", "z"];
        for (key, value) in nbt.child_tags {
            if !position_or_id.contains(&key.as_ref()) {
                placed.child_tags.insert(key, value);
            }
        }
        if is_randomizable_container(block) {
            let seed = random.next_i64();
            if placed.get_string("LootTable").is_some() {
                placed.put_long("LootTableSeed", seed);
            }
        }
    }
    level.add_block_entity(placed);
}

/// The NBT of a block entity without any data, if the block has one.
#[must_use]
pub fn new_block_entity(pos: Vector3<i32>, block: &Block) -> Option<NbtCompound> {
    let mut nbt = NbtCompound::new();
    nbt.put_string("id", format!("minecraft:{}", block_entity_type(block)?));
    nbt.put_int("x", pos.x);
    nbt.put_int("y", pos.y);
    nbt.put_int("z", pos.z);
    Some(nbt)
}

/// The type of the block entity a block has, without a namespace.
#[must_use]
pub fn block_entity_type(block: &Block) -> Option<&'static str> {
    BLOCK_ENTITY_TYPES
        .get(usize::from(block.block_entity_type))
        .copied()
}

/// Whether vanilla's block entity of the block is a `RandomizableContainer`.
fn is_randomizable_container(block: &Block) -> bool {
    matches!(
        block_entity_type(block),
        Some(
            "barrel"
                | "chest"
                | "crafter"
                | "decorated_pot"
                | "dispenser"
                | "dropper"
                | "hopper"
                | "shulker_box"
                | "trapped_chest"
        )
    )
}

/// Vanilla `RandomizableContainer.setBlockEntityLootTable`.
pub fn set_block_entity_loot_table(
    level: &mut dyn BlockPlacer,
    random: &mut RandomGenerator,
    pos: Vector3<i32>,
    loot_table: &str,
) {
    let block = level.get_block_state(&pos).to_block();
    if is_randomizable_container(block)
        && let Some(mut nbt) = new_block_entity(pos, block)
    {
        nbt.put_string("LootTable", loot_table.to_string());
        nbt.put_long("LootTableSeed", random.next_i64());
        level.add_block_entity(nbt);
    }
}

fn source_at(level: &dyn BlockPlacer, pos: Vector3<i32>) -> Option<&'static Fluid> {
    let (fluid, state) = Fluid::fluid_state_of(level.get_block_state(&pos));
    state.is_source.then_some(fluid)
}

/// Vanilla `SimpleWaterloggedBlock.placeLiquid`, which does nothing for a double slab.
fn place_liquid(level: &mut dyn BlockPlacer, pos: Vector3<i32>, source: &'static Fluid) {
    let state = level.get_block_state(&pos);
    let is_double_slab = state.to_block().has_tag(&tag::Block::MINECRAFT_SLABS)
        && SlabProperties::from_state_id(state).r#type == SlabType::Double;
    if source.id == Fluid::WATER.id
        && !is_double_slab
        && let Some(waterlogged) = state.to_state().set_waterlogged(true)
    {
        level.set_block_state(&pos, waterlogged);
        let delay = i32::from(source.flow_in(false).tick_delay);
        level.schedule_fluid_tick(BlockPos(pos), source, delay);
    }
}

/// Sources around the template flow into its blocks that can hold some.
fn fill_from_neighbors(
    level: &mut dyn BlockPlacer,
    mut to_fill: Vec<Vector3<i32>>,
    locked_fluids: &FxHashSet<Vector3<i32>>,
) {
    const DIRECTIONS: [BlockDirection; 5] = [
        BlockDirection::Up,
        BlockDirection::North,
        BlockDirection::East,
        BlockDirection::South,
        BlockDirection::West,
    ];
    let mut filled = true;
    while filled && !to_fill.is_empty() {
        filled = false;
        to_fill.retain(|pos| {
            let source = DIRECTIONS.into_iter().find_map(|direction| {
                let neighbor = *pos + direction.to_offset();
                source_at(level, neighbor).filter(|_| !locked_fluids.contains(&neighbor))
            });
            if let Some(source) = source {
                place_liquid(level, *pos, source);
                filled = true;
            }
            source.is_none()
        });
    }
}
