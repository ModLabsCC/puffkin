use puffkin_data::placed_feature::PlacedFeature as PlacedFeatureKey;
use puffkin_data::structures::{Structure, StructureKeys, StructureType};
use puffkin_data::translation;
use puffkin_util::identifier::Identifier;
use puffkin_util::math::block_box::BlockBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_world::world::BlockFlags;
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
use puffkin_core::world::generation_cache::WorldGenerationCache;
use puffkin_core::world::structure_placement::{JIGSAW_PIECE_FLAGS, generate_jigsaw};
use puffkin_core::world::{World, WorldPortal};
use puffkin_world::generation::feature::configured_features::{
    CONFIGURED_FEATURES, ConfiguredFeature,
};
use puffkin_world::generation::feature::features::tree::TreeFeature;
use puffkin_world::generation::feature::placed_features::{Feature, PLACED_FEATURES};
use puffkin_world::generation::height_limit::HeightLimitView;
use puffkin_world::generation::structure::structures::StructurePosition;
use puffkin_world::generation::structure::template::RegionPlacer;

use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::random::RandomGenerator;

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
static FEATURE_FAILED: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_PLACE_FEATURE_FAILED,
    translation::java::COMMANDS_PLACE_FEATURE_FAILED,
);
/// `ResourceOrIdArgument.ERROR_NO_SUCH_ELEMENT`
static FEATURE_INVALID: CommandErrorType<2> = CommandErrorType::new(
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
    translation::java::ARGUMENT_RESOURCE_OR_ID_NO_SUCH_ELEMENT,
);

const FEATURE_REGISTRY: &str = "minecraft:worldgen/feature";

const CHUNK_SIZE: i32 = 16;

/// The `pos` argument, or where the source is if the command has none.
fn placement_pos(context: &CommandContext) -> Result<BlockPos, CommandSyntaxError> {
    if context.get_argument::<Coordinates>("pos").is_err() {
        return Ok(BlockPos::containing_vec(context.source.position));
    }
    BlockPosArgumentType::get_loaded_block_pos(context, "pos")
}

/// Vanilla `PlaceCommand.checkLoaded`, for the chunks of two corners.
fn check_loaded(
    world: &World,
    min: Vector3<i32>,
    max: Vector3<i32>,
) -> Result<(), CommandSyntaxError> {
    if world.has_chunks_at(min.x, min.z, max.x, max.z) {
        Ok(())
    } else {
        Err(NOT_LOADED_ERROR_TYPE.create_without_context())
    }
}

/// Places a generated structure chunk by chunk, like the world generation does.
fn place_structure_start(world: &Arc<World>, start: &StructurePosition, flags: BlockFlags) {
    let mut cache = WorldGenerationCache::new(world.clone(), &start.start_pos);
    let mut level = RegionPlacer {
        chunk: &mut cache,
        block_registry: &WorldPortal(world.clone()),
    };
    let mut random = RandomGenerator::Shared(world.random().clone());
    let min_y = world.dimension.min_y;
    let mut collector = (start.collector.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
    let bounds = collector.get_bounding_box();
    for chunk_z in bounds.min.z >> 4..=bounds.max.z >> 4 {
        for chunk_x in bounds.min.x >> 4..=bounds.max.x >> 4 {
            let (x, z) = (chunk_x << 4, chunk_z << 4);
            let chunk_box = BlockBox::new(
                x,
                min_y,
                z,
                x + CHUNK_SIZE - 1,
                min_y + world.dimension.height,
                z + CHUNK_SIZE - 1,
            );
            collector.place_in_chunk(&mut level, &mut random, &chunk_box);
        }
    }
    drop(collector);
    cache.apply_with(flags);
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

        check_loaded(context.world(), block_pos.0, block_pos.0 + template.size)?;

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

        check_loaded(context.world(), block_pos.0, block_pos.0)?;
        if !generate_jigsaw(context.world(), &pool, &target, max_depth, block_pos, false) {
            return Err(JIGSAW_FAILED.create_without_context(TextComponent::text(pool)));
        }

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

        let block_pos = placement_pos(context)?;
        let world = context.world();

        let chunk_pos = block_pos.chunk_position();
        let start = (world.level.world_gen())
            .generate_structure_start(key, chunk_pos.x, chunk_pos.y)
            .ok_or_else(|| STRUCTURE_FAILED.create_without_context())?;
        let bounds = (start.collector.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_bounding_box();
        check_loaded(world, bounds.min, bounds.max)?;
        let flags = if Structure::get(&key).structure_type == StructureType::Jigsaw {
            JIGSAW_PIECE_FLAGS
        } else {
            BlockFlags::NOTIFY_LISTENERS
        };
        place_structure_start(world, &start, flags);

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

        let world = context.world();
        check_loaded(
            world,
            block_pos.0 - Vector3::new(CHUNK_SIZE, 0, CHUNK_SIZE),
            block_pos.0 + Vector3::new(CHUNK_SIZE, 0, CHUNK_SIZE),
        )?;

        let mut cache = WorldGenerationCache::new(world.clone(), &block_pos);
        let (min_y, height) = (cache.bottom_y(), cache.height());
        let placed = configured.generate(
            &mut cache,
            &WorldPortal(world.clone()),
            min_y,
            height,
            key,
            &mut RandomGenerator::Shared(world.random().clone()),
            block_pos,
        );
        if !placed {
            return Err(FEATURE_FAILED.create_without_context());
        }
        cache.apply_with(match configured {
            ConfiguredFeature::Tree(_) => TreeFeature::BLOCK_UPDATE_FLAGS,
            _ => BlockFlags::NOTIFY_ALL,
        });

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
