use puffkin_core::block::registry::BlockRegistry;
use puffkin_data::noise_settings::NoiseSettings;
use puffkin_data::placed_feature::PlacedFeature as PlacedFeatureKey;
use puffkin_data::structures::{Structure, StructureKeys, StructureType};
use puffkin_data::translation;
use puffkin_data::{Block, BlockStateId, Mirror, Rotation};
use puffkin_util::identifier::Identifier;
use puffkin_util::math::block_box::BlockBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_world::generation::proto_chunk::ProtoChunk;
use puffkin_world::world::{BlockAccessor, WorldPortalExt};
use std::sync::Arc;

use puffkin_core::block::entities::structure_block::{
    StructurePlacementSettings, place_structure_template_in_world,
};
use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::argument_type::JavaClientArgumentType;
use puffkin_core::command::argument_types::coordinates::Coordinates;
use puffkin_core::command::argument_types::coordinates::block_pos::{
    BlockPosArgumentType, NOT_LOADED_ERROR_TYPE,
};
use puffkin_core::command::argument_types::core::float::FloatArgumentType;
use puffkin_core::command::argument_types::core::integer::IntegerArgumentType;
use puffkin_core::command::argument_types::identifier::IdentifierArgumentType;
use puffkin_core::command::argument_types::registry_id::RegistryIdArgumentType;
use puffkin_core::command::argument_types::resource_or_tag::{
    ERROR_UNKNOWN_RESOURCE, STRUCTURE_REGISTRY,
};
use puffkin_core::command::argument_types::template::{
    TemplateMirrorArgumentType, TemplateNameArgumentType, TemplateRotationArgumentType,
};
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::command::errors::error_types::CommandErrorType;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::world::block_placer::WorldBlockPlacer;
use puffkin_world::generation::feature::configured_features::CONFIGURED_FEATURES;
use puffkin_world::generation::feature::placed_features::{Feature, PLACED_FEATURES};
use puffkin_world::generation::structure::structures::jigsaw::{
    PoolElementStructurePiece, place_pool_element_templates,
};
use puffkin_world::generation::structure::structures::jigsaw_placement::{
    DimensionPadding, JigsawPlacement, LiquidSettings, MaxDistance, PoolAliasLookup,
};
use puffkin_world::generation::structure::structures::{
    StructureGeneratorContext, create_chunk_random,
};
use puffkin_world::generation::structure::template::BlockPlacer;

use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::random::{
    RandomDeriverImpl, RandomGenerator, RandomImpl, legacy_rand::LegacyRand,
};

const DESCRIPTION: &str = "Places a structure template in the world.";
const PERMISSION: &str = "minecraft:command.place";

static TEMPLATE_NOT_FOUND: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_PLACE_TEMPLATE_INVALID,
    "commands.place.template.invalid",
);
static TEMPLATE_FAILED: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_PLACE_TEMPLATE_FAILED,
    "commands.place.template.failed",
);
static JIGSAW_FAILED: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_PLACE_JIGSAW_FAILED,
    "commands.place.jigsaw.failed",
);
static STRUCTURE_FAILED: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_PLACE_STRUCTURE_FAILED,
    translation::java::COMMANDS_PLACE_STRUCTURE_FAILED,
);
/// `ResourceOrIdArgument.ERROR_NO_SUCH_ELEMENT`
static FEATURE_INVALID: CommandErrorType<2> = CommandErrorType::new(
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
);

const FEATURE_REGISTRY: &str = "minecraft:worldgen/feature";

const CHUNK_DIM: i32 = 16;

/// Clamps a world Y into valid chunk bounds, placing the surface one block below the target.
fn ground_y(block_y: i32, chunk_min_y: i32, chunk_height: i32) -> i32 {
    (block_y - 1).clamp(chunk_min_y, chunk_min_y + chunk_height - 1)
}

/// Minimal `WorldPortalExt` implementation for synthetic chunk placement.
struct CommandBlockRegistry(Arc<BlockRegistry>);

impl WorldPortalExt for CommandBlockRegistry {
    fn can_place_at(
        &self,
        block: &puffkin_data::Block,
        state: &puffkin_data::BlockState,
        block_accessor: &dyn BlockAccessor,
        block_pos: &BlockPos,
    ) -> bool {
        self.0.can_place_at(
            None,
            None,
            block_accessor,
            None,
            block,
            state,
            block_pos,
            None,
            None,
        )
    }

    fn mirror(
        &self,
        block: &puffkin_data::Block,
        state_id: BlockStateId,
        mirror: Mirror,
    ) -> &'static puffkin_data::BlockState {
        block.mirror(state_id, mirror)
    }

    fn rotate(
        &self,
        block: &puffkin_data::Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static puffkin_data::BlockState {
        block.rotate(state_id, rotation)
    }

    fn spawn_mobs_for_chunk_generation(
        &self,
        _cache: &mut dyn puffkin_world::generation::proto_chunk::GenerationCache,
        _biome: &'static puffkin_data::biome::Biome,
        _chunk_x: i32,
        _chunk_z: i32,
    ) {
    }
}

/// The `pos` argument, or where the source is if the command has none.
fn placement_pos(context: &CommandContext) -> Result<BlockPos, CommandSyntaxError> {
    if context.get_argument::<Coordinates>("pos").is_err() {
        return Ok(BlockPos::containing_vec(context.source.position));
    }
    BlockPosArgumentType::get_loaded_block_pos(context, "pos")
}

struct PlaceTemplateExecutor {
    strict: bool,
}

impl CommandExecutor for PlaceTemplateExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let template_name = context.get_argument::<String>("template")?.clone();

        let block_pos = placement_pos(context)?;

        let Some(template) =
            puffkin_world::generation::structure::template::get_template(&template_name)
        else {
            return Err(
                TEMPLATE_NOT_FOUND.create_without_context(TextComponent::text(template_name))
            );
        };

        let end = block_pos.0 + template.size;
        if !context
            .world()
            .has_chunks_at(block_pos.0.x, block_pos.0.z, end.x, end.z)
        {
            return Err(NOT_LOADED_ERROR_TYPE.create_without_context());
        }

        let settings = StructurePlacementSettings {
            rotation: TemplateRotationArgumentType::get(context, "rotation").unwrap_or_default(),
            mirror: TemplateMirrorArgumentType::get(context, "mirror").unwrap_or_default(),
            integrity: FloatArgumentType::get(context, "integrity").unwrap_or(1.0),
            seed: IntegerArgumentType::get(context, "seed").map_or(0, i64::from),
            strict: self.strict,
            world_random: false,
        };
        if !place_structure_template_in_world(context.world(), &template, block_pos, &settings) {
            return Err(TEMPLATE_FAILED.create_without_context());
        }

        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_PLACE_TEMPLATE_SUCCESS,
                translation::bedrock::COMMANDS_PLACE_SUCCESS,
                TextComponent::text(template_name),
                TextComponent::text(block_pos.0.x.to_string()),
                TextComponent::text(block_pos.0.y.to_string()),
                TextComponent::text(block_pos.0.z.to_string())
            ),
            true,
        );

        Ok(1)
    }
}

struct PlaceJigsawExecutor;

impl CommandExecutor for PlaceJigsawExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let pool = context.get_argument::<Identifier>("pool")?.to_string();
        let target = context.get_argument::<Identifier>("target")?.to_string();
        let max_depth = *context.get_argument::<i32>("max_depth")?;

        let block_pos = placement_pos(context)?;

        let (_piece_count, placer) = {
            let seed = context.world().level_info.load().world_gen_settings.seed;
            let chunk_pos = block_pos.chunk_position();
            let world_gen = context.world().level.world_gen();
            let settings = NoiseSettings::from_dimension(world_gen.dimension());
            let mut structure_context = StructureGeneratorContext {
                seed,
                chunk_x: chunk_pos.x,
                chunk_z: chunk_pos.y,
                random: create_chunk_random(seed, chunk_pos.x, chunk_pos.y),
                sea_level: settings.sea_level,
                min_y: (settings.shape.min_y as i32).max(world_gen.dimension().min_y),
                height: settings
                    .shape
                    .height
                    .min(world_gen.dimension().height as u16),
                height_sampler: None,
                structure_key: None,
            };

            let position = JigsawPlacement::add_pieces(
                &mut structure_context,
                &pool,
                Some(&target),
                max_depth,
                block_pos,
                false,
                false,
                &MaxDistance::new(128),
                DimensionPadding::ZERO,
                LiquidSettings::ApplyWaterlog,
                &PoolAliasLookup::default(),
            )
            .ok_or_else(|| {
                JIGSAW_FAILED.create_without_context(TextComponent::text(pool.clone()))
            })?;

            let collector = position
                .collector
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let piece_count = collector.pieces.len();

            let mut placer = WorldBlockPlacer::new(context.world());
            for piece in &collector.pieces {
                if let Some(jigsaw_piece) =
                    piece.as_any().downcast_ref::<PoolElementStructurePiece>()
                {
                    place_pool_element_templates(jigsaw_piece, &mut placer, None, false);
                }
            }

            (piece_count, placer)
        };

        placer.finalize();
        context
            .world()
            .queue_block_updates(&placer.changed_positions);
        context.world().flush_block_updates();

        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_PLACE_JIGSAW_SUCCESS,
                translation::bedrock::COMMANDS_PLACE_SUCCESS,
                TextComponent::text(block_pos.0.x.to_string()),
                TextComponent::text(block_pos.0.y.to_string()),
                TextComponent::text(block_pos.0.z.to_string())
            ),
            true,
        );

        Ok(1)
    }
}

struct PlaceStructureExecutor;

#[allow(clippy::too_many_lines)]
impl CommandExecutor for PlaceStructureExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let structure_id = context.get_argument::<Identifier>("structure")?;
        let structure_name = structure_id.to_string();

        let key = StructureKeys::from_name(&structure_name).ok_or_else(|| {
            ERROR_UNKNOWN_RESOURCE.create_without_context(
                TextComponent::text(structure_name.clone()),
                TextComponent::text(STRUCTURE_REGISTRY.to_string()),
            )
        })?;

        let structure = Structure::get(&key);

        let block_pos = placement_pos(context)?;

        let seed = context.world().level_info.load().world_gen_settings.seed;
        let chunk_pos = block_pos.chunk_position();
        let mut random = create_chunk_random(seed, chunk_pos.x, chunk_pos.y);

        let (_piece_count, placer) = {
            let world_gen = context.world().level.world_gen();
            let settings = NoiseSettings::from_dimension(world_gen.dimension());

            if structure.structure_type == StructureType::Jigsaw {
                let pool = structure
                    .start_pool
                    .ok_or_else(|| STRUCTURE_FAILED.create_without_context())?;
                let size = structure
                    .size
                    .ok_or_else(|| STRUCTURE_FAILED.create_without_context())?;

                let min_y = (settings.shape.min_y as i32).max(world_gen.dimension().min_y);
                let height = settings
                    .shape
                    .height
                    .min(world_gen.dimension().height as u16);
                // Vanilla starts at the corner of the chunk and draws the aliases for that block.
                let start_y = structure
                    .start_height
                    .map_or(settings.sea_level, |start_height| {
                        start_height.get(&mut random, min_y as i8, height)
                    });
                let mut alias_random = LegacyRand::from_seed(seed as u64)
                    .next_splitter()
                    .split_pos(chunk_pos.x << 4, start_y, chunk_pos.y << 4);
                let pool_alias_lookup =
                    PoolAliasLookup::from_bindings(structure.pool_aliases, &mut alias_random);

                let position = JigsawPlacement::add_pieces(
                    &mut StructureGeneratorContext {
                        seed,
                        chunk_x: chunk_pos.x,
                        chunk_z: chunk_pos.y,
                        random,
                        sea_level: settings.sea_level,
                        min_y,
                        height,
                        height_sampler: None,
                        structure_key: Some(key),
                    },
                    pool,
                    structure.start_jigsaw_name,
                    size,
                    block_pos,
                    structure.use_expansion_hack.unwrap_or(false),
                    structure.project_start_to_heightmap.is_some(),
                    &MaxDistance::new(structure.max_distance_from_center.unwrap_or(128)),
                    DimensionPadding::ZERO,
                    LiquidSettings::ApplyWaterlog,
                    &pool_alias_lookup,
                )
                .ok_or_else(|| {
                    JIGSAW_FAILED
                        .create_without_context(TextComponent::text(structure_name.clone()))
                })?;

                let collector = position
                    .collector
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let piece_count = collector.pieces.len();

                let mut placer = WorldBlockPlacer::new(context.world());
                for piece in &collector.pieces {
                    if let Some(jigsaw_piece) =
                        piece.as_any().downcast_ref::<PoolElementStructurePiece>()
                    {
                        place_pool_element_templates(jigsaw_piece, &mut placer, None, false);
                    }
                }

                (piece_count, placer)
            } else {
                let position = puffkin_world::generation::structure::generate_structure_position(
                    &key,
                    structure,
                    StructureGeneratorContext {
                        seed,
                        chunk_x: chunk_pos.x,
                        chunk_z: chunk_pos.y,
                        random,
                        sea_level: settings.sea_level,
                        min_y: (settings.shape.min_y as i32).max(world_gen.dimension().min_y),
                        height: settings
                            .shape
                            .height
                            .min(world_gen.dimension().height as u16),
                        height_sampler: None,
                        structure_key: Some(key),
                    },
                )
                .ok_or_else(|| STRUCTURE_FAILED.create_without_context())?;

                let mut collector = position
                    .collector
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let piece_count = collector.pieces.len();

                let mut placer = WorldBlockPlacer::new(context.world());

                for piece in &collector.pieces {
                    if let Some(jigsaw_piece) =
                        piece.as_any().downcast_ref::<PoolElementStructurePiece>()
                    {
                        place_pool_element_templates(jigsaw_piece, &mut placer, None, false);
                    }
                }

                let has_non_jigsaw = collector.pieces.iter().any(|p| {
                    p.as_any()
                        .downcast_ref::<PoolElementStructurePiece>()
                        .is_none()
                });

                if has_non_jigsaw {
                    let reg = CommandBlockRegistry(context.world().block_registry.clone());

                    let mut min_x = i32::MAX;
                    let mut min_z = i32::MAX;
                    let mut max_x = i32::MIN;
                    let mut max_z = i32::MIN;

                    for piece in &collector.pieces {
                        if piece
                            .as_any()
                            .downcast_ref::<PoolElementStructurePiece>()
                            .is_none()
                        {
                            let bb = piece.bounding_box();
                            min_x = min_x.min(bb.min.x);
                            min_z = min_z.min(bb.min.z);
                            max_x = max_x.max(bb.max.x);
                            max_z = max_z.max(bb.max.z);
                        }
                    }

                    let start_cx = min_x >> 4;
                    let end_cx = max_x >> 4;
                    let start_cz = min_z >> 4;
                    let end_cz = max_z >> 4;

                    let mut rng = RandomGenerator::Shared(context.world().random().clone());

                    for cz in start_cz..=end_cz {
                        for cx in start_cx..=end_cx {
                            let mut chunk = ProtoChunk::new(cx, cz, &world_gen);
                            let chunk_min_y = chunk.bottom_y() as i32;
                            let chunk_height = chunk.height() as i32;
                            let surface_y = ground_y(block_pos.0.y, chunk_min_y, chunk_height);

                            // Seed heightmaps and fill below-surface with stone so
                            // pieces that carve through solid terrain have material
                            let ground = surface_y as i16;
                            chunk.flat_surface_height_map = [ground; 256];
                            chunk.flat_ocean_floor_height_map = [ground; 256];
                            chunk.flat_motion_blocking_height_map = [ground; 256];
                            chunk.flat_motion_blocking_no_leaves_height_map = [ground; 256];

                            for x in 0..CHUNK_DIM {
                                for z in 0..CHUNK_DIM {
                                    for y in chunk_min_y..surface_y {
                                        chunk.set_block_state(x, y, z, Block::STONE.default_state);
                                    }
                                    chunk.set_block_state(
                                        x,
                                        surface_y,
                                        z,
                                        Block::GRASS_BLOCK.default_state,
                                    );
                                }
                            }

                            let chunk_box = BlockBox::new(
                                cx << 4,
                                chunk_min_y,
                                cz << 4,
                                (cx << 4) + CHUNK_DIM - 1,
                                chunk_min_y + chunk_height - 1,
                                (cz << 4) + CHUNK_DIM - 1,
                            );

                            let snapshot =
                                snapshot_blocks(&chunk, cx, cz, chunk_min_y, chunk_height);

                            for piece in &mut collector.pieces {
                                if piece
                                    .as_any()
                                    .downcast_ref::<PoolElementStructurePiece>()
                                    .is_some()
                                {
                                    continue;
                                }
                                if piece.bounding_box().intersects(&chunk_box) {
                                    piece.place(&mut chunk, &reg, &mut rng, seed, &chunk_box);
                                }
                            }

                            apply_delta(
                                &chunk,
                                &snapshot,
                                cx,
                                cz,
                                chunk_min_y,
                                chunk_height,
                                &mut placer,
                            );

                            for nbt in chunk.pending_block_entities.drain(..) {
                                placer.block_entity_nbts.push(nbt);
                            }
                            for nbt in chunk.take_pending_structure_entities() {
                                placer.structure_entity_nbts.push((nbt, true));
                            }
                            for (nbt, finalize) in chunk.take_pending_template_entities() {
                                placer.structure_entity_nbts.push((nbt, finalize));
                            }
                        }
                    }
                }

                (piece_count, placer)
            }
        };

        placer.finalize();
        context
            .world()
            .queue_block_updates(&placer.changed_positions);
        context.world().flush_block_updates();

        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_PLACE_STRUCTURE_SUCCESS,
                translation::bedrock::COMMANDS_PLACE_SUCCESS,
                TextComponent::text(structure_name),
                TextComponent::text(block_pos.0.x.to_string()),
                TextComponent::text(block_pos.0.y.to_string()),
                TextComponent::text(block_pos.0.z.to_string())
            ),
            true,
        );

        Ok(1)
    }
}

struct PlaceFeatureExecutor;

impl CommandExecutor for PlaceFeatureExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let feature_id = context.get_argument::<Identifier>("feature")?;
        let feature_name = feature_id.to_string();

        let unknown_feature = || {
            FEATURE_INVALID.create_without_context(
                TextComponent::text(feature_name.clone()),
                TextComponent::text(FEATURE_REGISTRY),
            )
        };

        let key = PlacedFeatureKey::from_name(&feature_name).ok_or_else(unknown_feature)?;
        let placed = PLACED_FEATURES.get(&key).ok_or_else(unknown_feature)?;

        let configured = match &placed.feature {
            Feature::Named(name) => CONFIGURED_FEATURES.get(name).ok_or_else(unknown_feature)?,
            Feature::Inlined(f) => f.as_ref(),
        };

        let block_pos = placement_pos(context)?;

        let world_gen = context.world().level.world_gen();
        let cx = block_pos.0.x >> 4;
        let cz = block_pos.0.z >> 4;
        let mut chunk = ProtoChunk::new(cx, cz, &world_gen);
        let generation_bottom_y = chunk.generation_bottom_y();
        let generation_height = chunk.generation_height();
        let chunk_min_y = chunk.bottom_y() as i32;
        let chunk_height = chunk.height() as i32;
        let surface_y = ground_y(block_pos.0.y, chunk_min_y, chunk_height);

        let ground = surface_y as i16;
        chunk.flat_surface_height_map = [ground; 256];
        chunk.flat_ocean_floor_height_map = [ground; 256];
        chunk.flat_motion_blocking_height_map = [ground; 256];
        chunk.flat_motion_blocking_no_leaves_height_map = [ground; 256];

        // Feature generation runs against a synthetic solid terrain, not the
        // live chunk. Features that depend on existing air, caves, or fluids
        // may therefore differ from normal world generation.
        for x in 0..CHUNK_DIM {
            for z in 0..CHUNK_DIM {
                for y in chunk_min_y..surface_y {
                    chunk.set_block_state(x, y, z, Block::STONE.default_state);
                }
                chunk.set_block_state(x, surface_y, z, Block::GRASS_BLOCK.default_state);
            }
        }

        let snapshot = snapshot_blocks(&chunk, cx, cz, chunk_min_y, chunk_height);

        let reg = CommandBlockRegistry(context.world().block_registry.clone());
        let mut random = RandomGenerator::Shared(context.world().random().clone());

        configured.generate(
            &mut chunk,
            &reg,
            generation_bottom_y,
            generation_height,
            key,
            &mut random,
            block_pos,
        );

        let mut placer = WorldBlockPlacer::new(context.world());
        apply_delta(
            &chunk,
            &snapshot,
            cx,
            cz,
            chunk_min_y,
            chunk_height,
            &mut placer,
        );

        for nbt in chunk.pending_block_entities.drain(..) {
            placer.block_entity_nbts.push(nbt);
        }

        placer.finalize();
        context
            .world()
            .queue_block_updates(&placer.changed_positions);
        context.world().flush_block_updates();

        context.source.send_feedback(
            puffkin_macros::translate_cross!(
                translation::java::COMMANDS_PLACE_FEATURE_SUCCESS,
                translation::bedrock::COMMANDS_PLACE_SUCCESS,
                TextComponent::text(feature_name),
                TextComponent::text(block_pos.0.x.to_string()),
                TextComponent::text(block_pos.0.y.to_string()),
                TextComponent::text(block_pos.0.z.to_string())
            ),
            true,
        );

        Ok(1)
    }
}

fn snapshot_blocks(
    chunk: &ProtoChunk,
    cx: i32,
    cz: i32,
    min_y: i32,
    height: i32,
) -> Vec<BlockStateId> {
    let mut snap = Vec::with_capacity((CHUNK_DIM * height * CHUNK_DIM) as usize);
    for x in 0..CHUNK_DIM {
        for y in min_y..min_y + height {
            for z in 0..CHUNK_DIM {
                snap.push(chunk.get_block_state(&Vector3::new((cx << 4) + x, y, (cz << 4) + z)));
            }
        }
    }
    snap
}

fn apply_delta(
    chunk: &ProtoChunk,
    snapshot: &[BlockStateId],
    cx: i32,
    cz: i32,
    min_y: i32,
    height: i32,
    placer: &mut WorldBlockPlacer<'_>,
) {
    // The synthetic chunk is seeded with terrain so structure pieces can carve
    // against it. Applying the delta therefore intentionally propagates air
    // changes too, which can replace real terrain where a piece carved that
    // synthetic stone.
    let mut idx = 0usize;
    for x in 0..CHUNK_DIM {
        for y in min_y..min_y + height {
            for z in 0..CHUNK_DIM {
                let pos = Vector3::new((cx << 4) + x, y, (cz << 4) + z);
                let new_id = chunk.get_block_state(&pos);
                if new_id != snapshot[idx] {
                    placer.set_block_state(&pos, new_id.to_state());
                }
                idx += 1;
            }
        }
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let template_seed = argument("seed", IntegerArgumentType::any())
        .executes(PlaceTemplateExecutor { strict: false })
        .then(literal("strict").executes(PlaceTemplateExecutor { strict: true }));
    let template_integrity = argument("integrity", FloatArgumentType::new(0.0, 1.0))
        .executes(PlaceTemplateExecutor { strict: false })
        .then(template_seed);
    let template_mirror = argument("mirror", TemplateMirrorArgumentType)
        .executes(PlaceTemplateExecutor { strict: false })
        .then(template_integrity);
    let template_rotation = argument("rotation", TemplateRotationArgumentType)
        .executes(PlaceTemplateExecutor { strict: false })
        .then(template_mirror);

    dispatcher.register(
        command("place", DESCRIPTION)
            .requires(PERMISSION)
            .then(
                literal("template").then(
                    argument("template", TemplateNameArgumentType)
                        .executes(PlaceTemplateExecutor { strict: false })
                        .then(
                            argument("pos", BlockPosArgumentType)
                                .executes(PlaceTemplateExecutor { strict: false })
                                .then(template_rotation),
                        ),
                ),
            )
            .then(
                literal("jigsaw").then(
                    argument(
                        "pool",
                        RegistryIdArgumentType::with_names(
                            JavaClientArgumentType::ResourceKey {
                                identifier: Identifier::vanilla_static("worldgen/template_pool"),
                            },
                            || {
                                puffkin_world::generation::structure::template::all_pool_names()
                                    .iter()
                                    .map(|name| format!("minecraft:{name}"))
                                    .collect()
                            },
                            &["minecraft:village/plains/houses"],
                        ),
                    )
                    .then(
                        argument("target", IdentifierArgumentType).then(
                            argument("max_depth", IntegerArgumentType::new(1, 20))
                                .executes(PlaceJigsawExecutor)
                                .then(
                                    argument("pos", BlockPosArgumentType)
                                        .executes(PlaceJigsawExecutor),
                                ),
                        ),
                    ),
                ),
            )
            .then(
                literal("structure").then(
                    argument("structure", RegistryIdArgumentType::structure())
                        .executes(PlaceStructureExecutor)
                        .then(
                            argument("pos", BlockPosArgumentType).executes(PlaceStructureExecutor),
                        ),
                ),
            )
            .then(
                literal("feature").then(
                    argument("feature", RegistryIdArgumentType::placed_feature())
                        .executes(PlaceFeatureExecutor)
                        .then(argument("pos", BlockPosArgumentType).executes(PlaceFeatureExecutor)),
                ),
            ),
    );
}
