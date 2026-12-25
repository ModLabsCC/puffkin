#![allow(
    clippy::too_many_lines,
    clippy::collapsible_if,
    clippy::unnecessary_wraps,
    clippy::significant_drop_in_scrutinee,
    clippy::nonminimal_bool,
    clippy::if_not_else,
    clippy::explicit_auto_deref,
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::match_same_arms,
    clippy::struct_excessive_bools
)]

use crate::bossbar::{BossbarIdArgumentType, ERROR_UNKNOWN_BOSSBAR};
use crate::data::{TargetKind, make_target_arg};
use crate::item::get_slot_item;
use crate::scoreboard::set_score;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::command::argument_builder::{
    ArgumentBuilder, LiteralArgumentBuilder, RequiredArgumentBuilder, argument, command, literal,
};
use puffkin_core::command::argument_types::argument_type::JavaClientArgumentType;
use puffkin_core::command::argument_types::block_predicate::BlockPredicateArgumentType;
use puffkin_core::command::argument_types::client_parsed::ClientParsed;
use puffkin_core::command::argument_types::coordinates::block_pos::{
    BlockPosArgumentType, NOT_LOADED_ERROR_TYPE,
};
use puffkin_core::command::argument_types::coordinates::rotation::RotationArgumentType;
use puffkin_core::command::argument_types::coordinates::swizzle::SwizzleArgumentType;
use puffkin_core::command::argument_types::coordinates::vec3::Vec3ArgumentType;
use puffkin_core::command::argument_types::core::double::DoubleArgumentType;
use puffkin_core::command::argument_types::entity::EntityArgumentType;
use puffkin_core::command::argument_types::entity_anchor::{
    EntityAnchorArgumentType, EntityAnchorExt,
};
use puffkin_core::command::argument_types::heightmap::HeightmapArgumentType;
use puffkin_core::command::argument_types::identifier::IdentifierArgumentType;
use puffkin_core::command::argument_types::item_predicate::ItemPredicateArgumentType;
use puffkin_core::command::argument_types::loot_predicate::LootPredicateArgumentType;
use puffkin_core::command::argument_types::nbt_path::{NbtPath, NbtPathArgumentType};
use puffkin_core::command::argument_types::objective::{
    ObjectiveArgumentType, criterion_is_read_only,
};
use puffkin_core::command::argument_types::range::{FloatRangeArgumentType, IntRangeArgumentType};
use puffkin_core::command::argument_types::resource::{ENTITY_TYPE_ARGUMENT, ResourceArgument};
use puffkin_core::command::argument_types::resource_key::{
    BIOME_REGISTRY, DIMENSION_REGISTRY, ResourceKeyArgument,
};
use puffkin_core::command::argument_types::resource_or_tag::{
    ResourceOrTag, ResourceOrTagArgument,
};
use puffkin_core::command::argument_types::score_holder::{
    ResolvedScoreHolder, ScoreHolderArgumentType,
};
use puffkin_core::command::argument_types::slot::SlotsArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::context::command_source::{
    ResultValueTaker, ReturnValue, ReturnValueCallable, ReturnValueCallback,
};
use puffkin_core::command::data_accessor::{
    BlockDataAccessor, DataAccessor, EntityDataAccessor, StorageDataAccessor,
};
use puffkin_core::command::errors::command_syntax_error::CommandSyntaxError;
use puffkin_core::command::errors::error_types::CommandErrorType;
use puffkin_core::command::node::attached::{CommandNodeId, NodeId};
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::tree::Tree;
use puffkin_core::command::node::{
    CommandExecutor, CommandExecutorResult, RedirectModifier, RedirectModifierResult, Redirection,
};
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::mob::spawn::{EntitySpawnReason, finalize_spawn};
use puffkin_core::entity::r#type::from_type;
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_core::world::loot::LootContextParameters;
use puffkin_core::world::scoreboard::{
    NoTarget, Scoreboard, ScoreboardObjective, ScoreboardTarget,
};
use puffkin_core::world::stopwatches::Stopwatches;
use puffkin_data::command_registry::context_key_set;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::translation;
use puffkin_nbt::tag::NbtTag;
use puffkin_util::PermissionLvl;
use puffkin_util::identifier::Identifier;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector2::Vector2;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::TextComponent;
use puffkin_util::text::hover::HoverEvent;
use std::sync::Arc;
use uuid::Uuid;

const DESCRIPTION: &str = "Execute a command with a modified context.";
const PERMISSION: &str = "minecraft:command.execute";

static ERROR_INVALID_DIMENSION: CommandErrorType<1> =
    CommandErrorType::new("argument.dimension.invalid", "argument.dimension.invalid");

const ERROR_CONDITIONAL_FAILED: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMANDS_EXECUTE_CONDITIONAL_FAIL,
    translation::java::COMMANDS_EXECUTE_CONDITIONAL_FAIL,
);

const ERROR_CONDITIONAL_FAILED_COUNT: CommandErrorType<1> = CommandErrorType::new(
    translation::java::COMMANDS_EXECUTE_CONDITIONAL_FAIL_COUNT,
    translation::java::COMMANDS_EXECUTE_CONDITIONAL_FAIL_COUNT,
);

const ERROR_SOURCE_NOT_A_CONTAINER: CommandErrorType<3> = CommandErrorType::new(
    translation::java::COMMANDS_ITEM_SOURCE_NOT_A_CONTAINER,
    translation::java::COMMANDS_ITEM_SOURCE_NOT_A_CONTAINER,
);

fn execute_as_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let targets = EntityArgumentType::get_optional_entities(context, "targets")?;
    let mut sources = Vec::new();
    for target in targets {
        let mut source = context.source.as_ref().clone();
        let display_name = target.get_display_name();
        let name = target.get_name().get_text();
        source.entity = Some(target.clone());
        source.name = name;
        source.display_name = display_name;
        sources.push(Arc::new(source));
    }
    Ok(sources)
}

fn execute_at_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let targets = EntityArgumentType::get_optional_entities(context, "targets")?;
    let mut sources = Vec::new();
    for target in targets {
        let entity = target.get_entity();
        let mut source = context.source.as_ref().clone();
        source.position = entity.pos.load();
        source.rotation = Vector2::new(entity.yaw.load(), entity.pitch.load());
        source.world = Some(entity.world.load().clone());
        sources.push(Arc::new(source));
    }
    Ok(sources)
}

fn execute_in_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let dimension_key = ResourceKeyArgument::get_registry_key(
        context,
        "dimension",
        &Identifier::vanilla_static("dimension"),
        &ERROR_INVALID_DIMENSION,
    )?;
    let dimension_name = dimension_key.identifier.to_string();
    let server = context.server();
    let worlds = server.worlds.load();
    let target_world = worlds.iter().find(|w| w.world_key() == dimension_name);

    target_world.map_or_else(
        || Err(ERROR_INVALID_DIMENSION.create_without_context(TextComponent::text(dimension_name))),
        |target_world| {
            let mut source = context.source.as_ref().clone();
            source.world = Some(target_world.clone());
            Ok(vec![Arc::new(source)])
        },
    )
}

fn execute_positioned_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = Vec3ArgumentType::get_vector3(context, "pos")?;
    let mut source = context.source.as_ref().clone();
    source.position = pos;
    Ok(vec![Arc::new(source)])
}

fn execute_positioned_as_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let targets = EntityArgumentType::get_optional_entities(context, "targets")?;
    let mut sources = Vec::new();
    for target in targets {
        let mut source = context.source.as_ref().clone();
        source.position = target.get_entity().pos.load();
        sources.push(Arc::new(source));
    }
    Ok(sources)
}

fn execute_positioned_over_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let height_map = HeightmapArgumentType::get(context, "heightmap")?;
    let mut source = context.source.as_ref().clone();
    let pos = source.position;
    let height = source
        .world()
        .get_height(height_map, pos.x.floor() as i32, pos.z.floor() as i32)
        .ok_or_else(|| NOT_LOADED_ERROR_TYPE.create_without_context())?;
    source.position.y = f64::from(height);
    Ok(vec![Arc::new(source)])
}

fn execute_rotated_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let rot_coords = RotationArgumentType::get(context, "rot")?;
    let rot = rot_coords.rotation(&context.source);
    let mut source = context.source.as_ref().clone();
    source.rotation = rot;
    Ok(vec![Arc::new(source)])
}

fn execute_rotated_as_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let targets = EntityArgumentType::get_optional_entities(context, "targets")?;
    let mut sources = Vec::new();
    for target in targets {
        let entity = target.get_entity();
        let mut source = context.source.as_ref().clone();
        source.rotation = Vector2::new(entity.yaw.load(), entity.pitch.load());
        sources.push(Arc::new(source));
    }
    Ok(sources)
}

/// The number of matched entities, `None` when there is none.
fn count_entities(context: &CommandContext) -> Result<Option<i32>, CommandSyntaxError> {
    let targets = EntityArgumentType::get_optional_entities(context, "entities")?;
    Ok((!targets.is_empty()).then(|| i32::try_from(targets.len()).unwrap_or(i32::MAX)))
}

fn execute_if_entity_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if count_entities(context)?.is_some() {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_entity_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if count_entities(context)?.is_none() {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_align_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let swizzle = SwizzleArgumentType::get(context, "axes")?;
    let mut source = context.source.as_ref().clone();

    source.position = swizzle.align(source.position);

    Ok(vec![Arc::new(source)])
}

fn execute_anchored_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let anchor = EntityAnchorArgumentType::get(context, "anchor")?;
    let mut source = context.source.as_ref().clone();
    source.entity_anchor = anchor;
    Ok(vec![Arc::new(source)])
}

fn execute_facing_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = Vec3ArgumentType::get_vector3(context, "pos")?;
    let mut source = context.source.as_ref().clone();

    let dx = pos.x - source.position.x;
    let dy = pos.y - source.position.y;
    let dz = pos.z - source.position.z;

    let xz_dist = dx.hypot(dz);
    let yaw = (dz.atan2(dx).to_degrees() as f32) - 90.0;
    let pitch = -(dy.atan2(xz_dist).to_degrees() as f32);

    source.rotation = Vector2::new(yaw, pitch);
    Ok(vec![Arc::new(source)])
}

fn execute_facing_entity_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let targets = EntityArgumentType::get_optional_entities(context, "targets")?;
    let anchor = EntityAnchorArgumentType::get(context, "anchor")?;
    let mut sources = Vec::new();

    for target in targets {
        let target_pos = anchor.position_at_entity(target.get_entity());
        let mut source = context.source.as_ref().clone();

        let dx = target_pos.x - source.position.x;
        let dy = target_pos.y - source.position.y;
        let dz = target_pos.z - source.position.z;

        let xz_dist = dx.hypot(dz);
        let yaw = (dz.atan2(dx).to_degrees() as f32) - 90.0;
        let pitch = -(dy.atan2(xz_dist).to_degrees() as f32);

        source.rotation = Vector2::new(yaw, pitch);
        sources.push(Arc::new(source));
    }
    Ok(sources)
}

fn execute_if_block_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;
    let expected = BlockPredicateArgumentType::get(context, "block")?;

    if let Some(ref world) = context.source.world {
        let state_id = world.get_block_state_id(&pos);
        if expected.test(state_id, || world.get_block_entity_nbt(&pos)) {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_unless_block_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;
    let expected = BlockPredicateArgumentType::get(context, "block")?;

    if let Some(ref world) = context.source.world {
        let state_id = world.get_block_state_id(&pos);
        if !expected.test(state_id, || world.get_block_entity_nbt(&pos)) {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_if_loaded_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;

    if let Some(ref world) = context.source.world
        && world.is_loaded(&pos)
    {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_unless_loaded_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;

    if let Some(ref world) = context.source.world {
        if !world.is_loaded(&pos) {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_if_dimension_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let dimension_key = ResourceKeyArgument::get_registry_key(
        context,
        "dimension",
        &Identifier::vanilla_static("dimension"),
        &ERROR_INVALID_DIMENSION,
    )?;
    let dimension_name = dimension_key.identifier.to_string();

    if let Some(ref world) = context.source.world
        && world.world_key() == dimension_name
    {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_unless_dimension_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let dimension_key = ResourceKeyArgument::get_registry_key(
        context,
        "dimension",
        &Identifier::vanilla_static("dimension"),
        &ERROR_INVALID_DIMENSION,
    )?;
    let dimension_name = dimension_key.identifier.to_string();

    if let Some(ref world) = context.source.world {
        if world.world_key() != dimension_name {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_if_biome_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;
    let biome_arg = context.get_argument::<ResourceOrTag>("biome")?.clone();

    if let Some(ref world) = context.source.world {
        let biome = world.get_biome(&pos);
        let targets = biome_arg.biome_ids();

        if targets.contains(&biome.id) {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_unless_biome_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;
    let biome_arg = context.get_argument::<ResourceOrTag>("biome")?.clone();

    if let Some(ref world) = context.source.world {
        let biome = world.get_biome(&pos);
        let targets = biome_arg.biome_ids();

        if !targets.contains(&biome.id) {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn get_score_value(
    scoreboard: &Scoreboard,
    target: &str,
    objective: &str,
) -> Result<Option<i32>, CommandSyntaxError> {
    ObjectiveArgumentType::objective_or_error(scoreboard, objective)?;
    Ok(scoreboard
        .get_score(target, objective)
        .map(|score| score.value.0))
}

fn get_score(
    context: &CommandContext,
    target: &str,
    objective: &str,
) -> Result<Option<i32>, CommandSyntaxError> {
    let Some(world) = context.source.world.as_ref() else {
        return Ok(None);
    };
    let scoreboard = world
        .scoreboard
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    get_score_value(&scoreboard, target, objective)
}

const READ_ONLY_SCORE: &str = "Cannot modify read-only score";

const READ_ONLY_STORE_ERROR: CommandErrorType<0> = CommandErrorType::new(
    translation::java::COMMAND_FAILED,
    translation::java::COMMAND_FAILED,
);

struct StoreScore {
    world: Arc<World>,
    targets: Vec<ResolvedScoreHolder>,
    objective: ScoreboardObjective,
    store_result: bool,
}

impl ReturnValueCallable for StoreScore {
    fn call(&self, result: ReturnValue) -> Result<(), CommandSyntaxError> {
        let value = stored_amount(result, self.store_result);
        let mut scoreboard = self
            .world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        write_stored_score(
            &mut scoreboard,
            self.world.as_ref(),
            &self.targets,
            &self.objective,
            value,
        )
    }
}

fn stored_amount(result: ReturnValue, store_result: bool) -> i32 {
    if store_result {
        result.result_value()
    } else {
        i32::from(result.success_value())
    }
}

fn write_stored_score(
    scoreboard: &mut Scoreboard,
    target: &impl ScoreboardTarget,
    targets: &[ResolvedScoreHolder],
    objective: &ScoreboardObjective,
    value: i32,
) -> Result<(), CommandSyntaxError> {
    let exists = scoreboard.get_objective(&objective.name).is_some();
    if criterion_is_read_only(&objective.criterion) {
        // Vanilla creates the first holder's score before it finds out that it cannot be set.
        if exists
            && let Some(holder) = targets.first()
            && scoreboard
                .get_score(&holder.name, &objective.name)
                .is_none()
        {
            scoreboard.set_score_value(&NoTarget, &holder.name, &objective.name, 0);
        }
        return Err(read_only_store_error());
    }
    // The command may have removed the objective, vanilla then keeps a score nobody can see.
    if exists {
        for holder in targets {
            set_score(scoreboard, target, holder, &objective.name, value);
        }
    }
    Ok(())
}

fn read_only_store_error() -> CommandSyntaxError {
    #[expect(
        deprecated,
        reason = "vanilla reports command.failed and puts this text on the hover"
    )]
    let message = TextComponent::translate(translation::java::COMMAND_FAILED, Vec::new())
        .hover_event(HoverEvent::show_text(TextComponent::text(READ_ONLY_SCORE)));
    CommandSyntaxError::create_without_context(&READ_ONLY_STORE_ERROR, message)
}

fn store_score(context: &CommandContext, store_result: bool) -> RedirectModifierResult {
    let targets = ScoreHolderArgumentType::get_score_holders(context, "targets")?;
    let objective_name = ObjectiveArgumentType::get(context, "objective")?;
    let world = context.source.world().clone();
    let objective = {
        let scoreboard = world
            .scoreboard
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ObjectiveArgumentType::objective_or_error(&scoreboard, objective_name)?.clone()
    };

    let callback: ReturnValueCallback = Arc::new(StoreScore {
        world,
        targets,
        objective,
        store_result,
    });
    let source = context
        .source
        .as_ref()
        .clone()
        .merge_command_result_taker(&ResultValueTaker(vec![callback]));
    Ok(vec![Arc::new(source)])
}

fn score_store(store_result: bool) -> LiteralArgumentBuilder {
    literal("score").then(argument("targets", ScoreHolderArgumentType::Multiple).then(
        argument("objective", ObjectiveArgumentType).redirect_with_modifier(
            Redirection::Root,
            RedirectModifier::Custom(Arc::new(move |context| store_score(context, store_result))),
        ),
    ))
}

struct StoreBossbar {
    server: Arc<Server>,
    id: String,
    store_into_value: bool,
    store_result: bool,
}

impl ReturnValueCallable for StoreBossbar {
    fn call(&self, result: ReturnValue) -> Result<(), CommandSyntaxError> {
        let value = stored_amount(result, self.store_result);
        let mut bossbars = self
            .server
            .bossbars
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A removed boss bar or an unchanged value is not an error in vanilla either.
        let _ = if self.store_into_value {
            bossbars.update_value(&self.server, self.id.clone(), value)
        } else {
            bossbars.update_max(&self.server, self.id.clone(), value)
        };
        Ok(())
    }
}

fn store_bossbar(
    context: &CommandContext,
    store_into_value: bool,
    store_result: bool,
) -> RedirectModifierResult {
    let id = BossbarIdArgumentType::get(context, "id")?;
    let server = context.source.server().clone();
    let exists = server
        .bossbars
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .has_bossbar(&id);
    if !exists {
        return Err(ERROR_UNKNOWN_BOSSBAR.create_without_context(TextComponent::text(id)));
    }

    let callback: ReturnValueCallback = Arc::new(StoreBossbar {
        server,
        id,
        store_into_value,
        store_result,
    });
    let source = context
        .source
        .as_ref()
        .clone()
        .merge_command_result_taker(&ResultValueTaker(vec![callback]));
    Ok(vec![Arc::new(source)])
}

fn bossbar_store(store_result: bool) -> LiteralArgumentBuilder {
    let target = |store_into_value: bool| {
        RedirectModifier::Custom(Arc::new(move |context| {
            store_bossbar(context, store_into_value, store_result)
        }))
    };
    literal("bossbar").then(
        argument("id", BossbarIdArgumentType)
            .then(literal("value").redirect_with_modifier(Redirection::Root, target(true)))
            .then(literal("max").redirect_with_modifier(Redirection::Root, target(false))),
    )
}

#[derive(Clone, Copy)]
enum StoreNumberType {
    Int,
    Float,
    Short,
    Long,
    Double,
    Byte,
}

impl StoreNumberType {
    const ALL: [(Self, &'static str); 6] = [
        (Self::Int, "int"),
        (Self::Float, "float"),
        (Self::Short, "short"),
        (Self::Long, "long"),
        (Self::Double, "double"),
        (Self::Byte, "byte"),
    ];

    /// Mirrors the per-type constructors in vanilla's `ExecuteCommand.wrapStores`.
    fn create_tag(self, value: i32, scale: f64) -> NbtTag {
        let scaled = f64::from(value) * scale;
        match self {
            Self::Int => NbtTag::Int(scaled as i32),
            Self::Float => NbtTag::Float(scaled as f32),
            // Java narrows double to short/byte through int, so these wrap instead of saturating.
            Self::Short => NbtTag::Short((scaled as i32) as i16),
            Self::Long => NbtTag::Long(scaled as i64),
            Self::Double => NbtTag::Double(scaled),
            Self::Byte => NbtTag::Byte((scaled as i32) as i8),
        }
    }
}

struct StoreData {
    accessor: Arc<dyn DataAccessor>,
    path: NbtPath,
    number_type: StoreNumberType,
    scale: f64,
    store_result: bool,
}

impl ReturnValueCallable for StoreData {
    fn call(&self, result: ReturnValue) -> Result<(), CommandSyntaxError> {
        let value = stored_amount(result, self.store_result);
        // Vanilla swallows every syntax error raised while writing the stored value.
        let _ = (|| {
            let mut root = NbtTag::Compound(self.accessor.get_data()?);
            self.path
                .set(&mut root, self.number_type.create_tag(value, self.scale))?;
            if let NbtTag::Compound(data) = root {
                self.accessor.set_data(&data)?;
            }
            Ok::<(), CommandSyntaxError>(())
        })();
        Ok(())
    }
}

fn store_data(
    context: &CommandContext,
    target_kind: TargetKind,
    number_type: StoreNumberType,
    store_result: bool,
) -> RedirectModifierResult {
    let accessor: Arc<dyn DataAccessor> = Arc::from(target_kind.access(context, "target")?);
    let path = NbtPathArgumentType::get(context, "path")?.clone();
    let scale = DoubleArgumentType::get(context, "scale")?;

    let callback: ReturnValueCallback = Arc::new(StoreData {
        accessor,
        path,
        number_type,
        scale,
        store_result,
    });
    let source = context
        .source
        .as_ref()
        .clone()
        .merge_command_result_taker(&ResultValueTaker(vec![callback]));
    Ok(vec![Arc::new(source)])
}

fn data_store(
    target_kind: TargetKind,
    name: &'static str,
    store_result: bool,
) -> LiteralArgumentBuilder {
    let mut path = argument("path", NbtPathArgumentType);
    for (number_type, type_name) in StoreNumberType::ALL {
        path = path.then(literal(type_name).then(
            argument("scale", DoubleArgumentType::any()).redirect_with_modifier(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(move |context| {
                    store_data(context, target_kind, number_type, store_result)
                })),
            ),
        ));
    }
    literal(name).then(make_target_arg(target_kind, "target").then(path))
}

fn store_targets(store_result: bool) -> LiteralArgumentBuilder {
    let mode = if store_result { "result" } else { "success" };
    literal(mode)
        .then(score_store(store_result))
        .then(bossbar_store(store_result))
        .then(data_store(TargetKind::Entity, "entity", store_result))
        .then(data_store(TargetKind::Block, "block", store_result))
        .then(data_store(TargetKind::Storage, "storage", store_result))
}

struct ConditionalExecutor(fn(&CommandContext) -> RedirectModifierResult);

impl CommandExecutor for ConditionalExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        if (self.0)(context)?.is_empty() {
            return Err(ERROR_CONDITIONAL_FAILED.create_without_context());
        }
        context.source.send_feedback(
            TextComponent::translate_cross(
                translation::java::COMMANDS_EXECUTE_CONDITIONAL_PASS,
                translation::java::COMMANDS_EXECUTE_CONDITIONAL_PASS,
                [],
            ),
            false,
        );
        Ok(1)
    }
}

/// A terminal `if`/`unless` that reports how many things matched, like vanilla's numeric handler.
/// The count is `None` when the test did not match.
struct NumericConditionalExecutor {
    expected: bool,
    count: fn(&CommandContext) -> Result<Option<i32>, CommandSyntaxError>,
}

impl CommandExecutor for NumericConditionalExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let count = (self.count)(context)?;
        match (self.expected, count) {
            (true, Some(count)) => {
                context.source.send_feedback(
                    TextComponent::translate_cross(
                        translation::java::COMMANDS_EXECUTE_CONDITIONAL_PASS_COUNT,
                        translation::java::COMMANDS_EXECUTE_CONDITIONAL_PASS_COUNT,
                        [TextComponent::text(count.to_string())],
                    ),
                    false,
                );
                Ok(count)
            }
            (false, None) => {
                context.source.send_feedback(
                    TextComponent::translate_cross(
                        translation::java::COMMANDS_EXECUTE_CONDITIONAL_PASS,
                        translation::java::COMMANDS_EXECUTE_CONDITIONAL_PASS,
                        [],
                    ),
                    false,
                );
                Ok(1)
            }
            (false, Some(count)) => Err(ERROR_CONDITIONAL_FAILED_COUNT
                .create_without_context(TextComponent::text(count.to_string()))),
            (true, None) => Err(ERROR_CONDITIONAL_FAILED.create_without_context()),
        }
    }
}

fn add_conditional(
    builder: RequiredArgumentBuilder,
    modifier: fn(&CommandContext) -> RedirectModifierResult,
) -> RequiredArgumentBuilder {
    builder
        .fork(
            Redirection::Root,
            RedirectModifier::Custom(Arc::new(modifier)),
        )
        .executes(ConditionalExecutor(modifier))
}

/// The number of matching items in `stacks`, `None` when there is none, like `countItems`.
fn count_items(
    context: &CommandContext,
    stacks: impl Iterator<Item = ItemStack>,
) -> Result<Option<i32>, CommandSyntaxError> {
    let predicate = ItemPredicateArgumentType::get(context, "item_predicate")?;
    let count = stacks
        .filter(|stack| !stack.is_empty() && predicate.test(stack))
        .map(|stack| i32::from(stack.item_count))
        .sum::<i32>();
    Ok((count > 0).then_some(count))
}

fn count_block_items(context: &CommandContext) -> Result<Option<i32>, CommandSyntaxError> {
    let pos = BlockPosArgumentType::get_loaded_block_pos(context, "source")?;
    let slots = SlotsArgumentType::get(context, "slots")?;
    let inventory = context
        .source
        .world()
        .get_block_entity(&pos)
        .and_then(BlockEntity::get_inventory)
        .ok_or_else(|| {
            ERROR_SOURCE_NOT_A_CONTAINER.create_without_context(
                TextComponent::text(pos.0.x.to_string()),
                TextComponent::text(pos.0.y.to_string()),
                TextComponent::text(pos.0.z.to_string()),
            )
        })?;
    count_items(
        context,
        slots
            .iter()
            .filter(|slot| **slot < inventory.size())
            .map(|slot| inventory.get_stack(*slot)),
    )
}

fn count_entity_items(context: &CommandContext) -> Result<Option<i32>, CommandSyntaxError> {
    let targets = EntityArgumentType::get_entities(context, "source")?;
    let slots = SlotsArgumentType::get(context, "slots")?;
    count_items(
        context,
        targets.iter().flat_map(|target| {
            slots
                .iter()
                .filter_map(move |slot| get_slot_item(target.as_ref(), *slot))
        }),
    )
}

fn items_slots_node(
    expected: bool,
    count: fn(&CommandContext) -> Result<Option<i32>, CommandSyntaxError>,
) -> RequiredArgumentBuilder {
    argument(
        "slots",
        ClientParsed::new(
            SlotsArgumentType,
            JavaClientArgumentType::SlotSource {
                context: context_key_set::COMMAND_SLOT_SOURCE,
            },
        ),
    )
    .then(
        argument("item_predicate", ItemPredicateArgumentType)
            .fork(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(move |context: &CommandContext| {
                    if count(context)?.is_some() == expected {
                        Ok(vec![context.source.clone()])
                    } else {
                        Ok(vec![])
                    }
                })),
            )
            .executes(NumericConditionalExecutor { expected, count }),
    )
}

/// The `items` condition, `expected` is false for `unless`.
fn items_condition(expected: bool) -> LiteralArgumentBuilder {
    literal("items")
        .then(
            literal("entity").then(
                argument("source", EntityArgumentType::Entities)
                    .then(items_slots_node(expected, count_entity_items)),
            ),
        )
        .then(
            literal("block").then(
                argument("source", BlockPosArgumentType)
                    .then(items_slots_node(expected, count_block_items)),
            ),
        )
}

fn execute_if_score_matches_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let range = IntRangeArgumentType::get(context, "range")?;

    if let Some(score) = get_score(context, &target, target_obj)? {
        if range.matches(score) {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_unless_score_matches_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let range = IntRangeArgumentType::get(context, "range")?;

    if let Some(score) = get_score(context, &target, target_obj)? {
        if !range.matches(score) {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_if_score_eq_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a == b {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_if_score_lt_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a < b {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_if_score_le_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a <= b {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_if_score_gt_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a > b {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_if_score_ge_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a >= b {
            return Ok(vec![context.source.clone()]);
        }
    }
    Ok(vec![])
}

fn execute_unless_score_eq_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a != b {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_unless_score_lt_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a >= b {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_unless_score_le_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a > b {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_unless_score_gt_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a <= b {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

fn execute_unless_score_ge_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let target = ScoreHolderArgumentType::get_score_holder(context, "target")?.name;
    let target_obj = ObjectiveArgumentType::get(context, "targetObjective")?;
    let target_score = get_score(context, &target, target_obj)?;
    let source = ScoreHolderArgumentType::get_score_holder(context, "source")?.name;
    let source_obj = ObjectiveArgumentType::get(context, "sourceObjective")?;

    if let (Some(a), Some(b)) = (target_score, get_score(context, &source, source_obj)?) {
        if a < b {
            return Ok(vec![context.source.clone()]);
        }
    } else {
        return Ok(vec![context.source.clone()]);
    }
    Ok(vec![])
}

/// The number of compared blocks, `None` when the regions differ.
fn count_blocks_match(
    context: &CommandContext,
    masked: bool,
) -> Result<Option<i32>, CommandSyntaxError> {
    let start = BlockPosArgumentType::get_block_pos(context, "start")?;
    let end = BlockPosArgumentType::get_block_pos(context, "end")?;
    let destination = BlockPosArgumentType::get_block_pos(context, "destination")?;

    if let Some(ref world) = context.source.world {
        let min_x = start.0.x.min(end.0.x);
        let max_x = start.0.x.max(end.0.x);
        let min_y = start.0.y.min(end.0.y);
        let max_y = start.0.y.max(end.0.y);
        let min_z = start.0.z.min(end.0.z);
        let max_z = start.0.z.max(end.0.z);

        let dx = destination.0.x - min_x;
        let dy = destination.0.y - min_y;
        let dz = destination.0.z - min_z;

        let mut count = 0i32;
        for y in min_y..=max_y {
            for z in min_z..=max_z {
                for x in min_x..=max_x {
                    let src_pos = BlockPos::new(x, y, z);
                    let dst_pos = BlockPos::new(x + dx, y + dy, z + dz);
                    let src_block = world.get_block(&src_pos);
                    let dst_block = world.get_block(&dst_pos);

                    if masked && src_block.is_air() {
                        continue;
                    }
                    if src_block != dst_block {
                        return Ok(None);
                    }
                    count = count.saturating_add(1);
                }
            }
        }
        return Ok(Some(count));
    }
    Ok(None)
}

fn execute_if_blocks_all_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if count_blocks_match(context, false)?.is_some() {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_if_blocks_masked_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if count_blocks_match(context, true)?.is_some() {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_blocks_all_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if count_blocks_match(context, false)?.is_none() {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_blocks_masked_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if count_blocks_match(context, true)?.is_none() {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn check_data_matches(
    context: &CommandContext,
    is_block: bool,
    is_entity: bool,
) -> Result<bool, CommandSyntaxError> {
    let path = context.get_argument::<NbtPath>("path")?;
    let tags = if is_block {
        let pos = BlockPosArgumentType::get_block_pos(context, "pos")?;
        let world = context.source.world().clone();
        let accessor = BlockDataAccessor::new(pos, world)?;
        let data = accessor.get_data()?;
        path.get(&NbtTag::Compound(data))?
    } else if is_entity {
        let entity = EntityArgumentType::get_entity(context, "target")?;
        let accessor = EntityDataAccessor::new(entity);
        let data = accessor.get_data()?;
        path.get(&NbtTag::Compound(data))?
    } else {
        let id = context.get_argument::<Identifier>("id")?;
        let server = context.server().clone();
        let accessor = StorageDataAccessor::new(id.to_string(), server);
        let data = accessor.get_data()?;
        path.get(&NbtTag::Compound(data))?
    };
    Ok(!tags.is_empty())
}

fn execute_if_data_block_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if check_data_matches(context, true, false)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_if_data_entity_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if check_data_matches(context, false, true)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_if_data_storage_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if check_data_matches(context, false, false)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_data_block_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if !check_data_matches(context, true, false)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_data_entity_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if !check_data_matches(context, false, true)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_data_storage_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if !check_data_matches(context, false, false)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn check_stopwatch_matches(context: &CommandContext) -> Result<bool, CommandSyntaxError> {
    let id = context.get_argument::<Identifier>("id")?;
    let range = FloatRangeArgumentType::get(context, "range")?;
    let stopwatches = context
        .server()
        .stopwatches
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let id_str = id.to_string();
    let Some(stopwatch) = stopwatches.get(&id_str) else {
        return Err(crate::stopwatch::ERROR_DOES_NOT_EXIST
            .create_without_context(TextComponent::text(id_str)));
    };
    let now = Stopwatches::current_time();
    let elapsed = stopwatch.elapsed_seconds(now);
    Ok(range.matches(elapsed))
}

fn execute_if_stopwatch_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if check_stopwatch_matches(context)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn execute_unless_stopwatch_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    if !check_stopwatch_matches(context)? {
        Ok(vec![context.source.clone()])
    } else {
        Ok(vec![])
    }
}

fn check_predicate(context: &CommandContext) -> Result<bool, CommandSyntaxError> {
    let world = context.world();
    LootPredicateArgumentType::get(context, "predicate")?.test(&LootContextParameters {
        world: Some(world),
        position: Some(context.source.position),
        this_entity: context.source.entity.as_deref(),
        world_time: world.level_info.load().day_time as u64,
        ..Default::default()
    })
}

fn execute_if_predicate_modifier(context: &CommandContext) -> RedirectModifierResult {
    Ok(if check_predicate(context)? {
        vec![context.source.clone()]
    } else {
        vec![]
    })
}

fn execute_unless_predicate_modifier(context: &CommandContext) -> RedirectModifierResult {
    Ok(if check_predicate(context)? {
        vec![]
    } else {
        vec![context.source.clone()]
    })
}

fn execute_summon_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let entity_type = ResourceArgument::get_summonable_entity_type(context, "entity")?;
    let entity = from_type(
        entity_type,
        context.source.position,
        context.source.world(),
        Uuid::new_v4(),
    );
    finalize_spawn(
        &entity,
        context.source.world(),
        EntitySpawnReason::Command,
        None,
    );
    context.source.world().spawn_entity(entity.clone());
    let mut source = context.source.as_ref().clone();
    source.entity = Some(entity);
    Ok(vec![Arc::new(source)])
}

fn execute_on_owner_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        let world = context.source.world();
        if let Some(mob) = entity.get_mob() {
            if let Some(owner_uuid) = mob.get_owner_uuid() {
                if let Some(owner) = world.get_player_by_uuid(owner_uuid) {
                    let mut source = context.source.as_ref().clone();
                    let name = owner.get_name().get_text();
                    let display_name = owner.get_display_name();
                    source.entity = Some(owner);
                    source.name = name;
                    source.display_name = display_name;
                    sources.push(Arc::new(source));
                }
            }
        }
    }
    Ok(sources)
}

fn execute_on_leasher_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        if let Some(leasher) = entity.get_entity().get_leash_holder() {
            let mut source = context.source.as_ref().clone();
            let name = leasher.get_name().get_text();
            let display_name = leasher.get_display_name();
            source.entity = Some(leasher);
            source.name = name;
            source.display_name = display_name;
            sources.push(Arc::new(source));
        }
    }
    Ok(sources)
}

fn execute_on_target_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        if let Some(mob) = entity.get_mob() {
            if let Some(target) = mob.get_mob_entity().get_target() {
                let mut source = context.source.as_ref().clone();
                let name = target.get_name().get_text();
                let display_name = target.get_display_name();
                source.entity = Some(target);
                source.name = name;
                source.display_name = display_name;
                sources.push(Arc::new(source));
            }
        }
    }
    Ok(sources)
}

fn execute_on_attacker_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        if let Some(living) = entity.get_living_entity()
            && let Some(attacker) = living.get_last_hurt_by_mob()
        {
            let mut source = context.source.as_ref().clone();
            let name = attacker.get_name().get_text();
            let display_name = attacker.get_display_name();
            source.entity = Some(attacker);
            source.name = name;
            source.display_name = display_name;
            sources.push(Arc::new(source));
        }
    }
    Ok(sources)
}

fn execute_on_vehicle_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        if let Some(vehicle) = entity.get_entity().get_vehicle() {
            let mut source = context.source.as_ref().clone();
            let name = vehicle.get_name().get_text();
            let display_name = vehicle.get_display_name();
            source.entity = Some(vehicle);
            source.name = name;
            source.display_name = display_name;
            sources.push(Arc::new(source));
        }
    }
    Ok(sources)
}

fn execute_on_controller_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        if let Some(controller) = entity
            .get_entity()
            .passengers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .first()
            .cloned()
        {
            let mut source = context.source.as_ref().clone();
            let name = controller.get_name().get_text();
            let display_name = controller.get_display_name();
            source.entity = Some(controller);
            source.name = name;
            source.display_name = display_name;
            sources.push(Arc::new(source));
        }
    }
    Ok(sources)
}

fn execute_on_origin_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    execute_on_owner_modifier(context)
}

fn execute_on_passengers_modifier(
    context: &CommandContext,
) -> puffkin_core::command::node::RedirectModifierResult {
    let mut sources = Vec::new();
    if let Some(ref entity) = context.source.entity {
        let passengers = entity
            .get_entity()
            .passengers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for passenger in passengers {
            let mut source = context.source.as_ref().clone();
            let name = passenger.get_name().get_text();
            let display_name = passenger.get_display_name();
            source.entity = Some(passenger);
            source.name = name;
            source.display_name = display_name;
            sources.push(Arc::new(source));
        }
    }
    Ok(sources)
}

#[allow(clippy::too_many_lines)]
pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Two),
    ));

    let builder = command("execute", DESCRIPTION)
        .requires(PERMISSION)
        .then(literal("run").redirect(Redirection::Root))
        .then(
            literal("as").then(argument("targets", EntityArgumentType::Entities).fork(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(execute_as_modifier)),
            )),
        )
        .then(
            literal("at").then(argument("targets", EntityArgumentType::Entities).fork(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(execute_at_modifier)),
            )),
        )
        .then(literal("in").then(
            argument("dimension", ResourceKeyArgument(DIMENSION_REGISTRY)).redirect_with_modifier(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(execute_in_modifier)),
            ),
        ))
        .then(
            literal("positioned")
                .then(
                    literal("as").then(argument("targets", EntityArgumentType::Entities).fork(
                        Redirection::Root,
                        RedirectModifier::Custom(Arc::new(execute_positioned_as_modifier)),
                    )),
                )
                .then(literal("over").then(
                    argument("heightmap", HeightmapArgumentType).redirect_with_modifier(
                        Redirection::Root,
                        RedirectModifier::Custom(Arc::new(execute_positioned_over_modifier)),
                    ),
                ))
                .then(
                    argument("pos", Vec3ArgumentType::Default).redirect_with_modifier(
                        Redirection::Root,
                        RedirectModifier::Custom(Arc::new(execute_positioned_modifier)),
                    ),
                ),
        )
        .then(
            literal("rotated")
                .then(
                    literal("as").then(argument("targets", EntityArgumentType::Entities).fork(
                        Redirection::Root,
                        RedirectModifier::Custom(Arc::new(execute_rotated_as_modifier)),
                    )),
                )
                .then(
                    argument("rot", RotationArgumentType).redirect_with_modifier(
                        Redirection::Root,
                        RedirectModifier::Custom(Arc::new(execute_rotated_modifier)),
                    ),
                ),
        )
        .then(literal("align").then(
            argument("axes", SwizzleArgumentType).redirect_with_modifier(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(execute_align_modifier)),
            ),
        ))
        .then(literal("anchored").then(
            argument("anchor", EntityAnchorArgumentType).redirect_with_modifier(
                Redirection::Root,
                RedirectModifier::Custom(Arc::new(execute_anchored_modifier)),
            ),
        ))
        .then(
            literal("facing")
                .then(literal("entity").then(
                    argument("targets", EntityArgumentType::Entities).then(
                        argument("anchor", EntityAnchorArgumentType).fork(
                            Redirection::Root,
                            RedirectModifier::Custom(Arc::new(execute_facing_entity_modifier)),
                        ),
                    ),
                ))
                .then(
                    argument("pos", Vec3ArgumentType::Default).redirect_with_modifier(
                        Redirection::Root,
                        RedirectModifier::Custom(Arc::new(execute_facing_modifier)),
                    ),
                ),
        )
        .then(literal("summon").then(
            argument("entity", ENTITY_TYPE_ARGUMENT.clone()).redirect_with_modifier(
                Redirection::Root,
                RedirectModifier::Summon(Arc::new(execute_summon_modifier)),
            ),
        ))
        .then(
            literal("on")
                .then(literal("owner").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_owner_modifier)),
                ))
                .then(literal("leasher").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_leasher_modifier)),
                ))
                .then(literal("target").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_target_modifier)),
                ))
                .then(literal("attacker").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_attacker_modifier)),
                ))
                .then(literal("vehicle").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_vehicle_modifier)),
                ))
                .then(literal("controller").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_controller_modifier)),
                ))
                .then(literal("origin").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_origin_modifier)),
                ))
                .then(literal("passengers").fork(
                    Redirection::Root,
                    RedirectModifier::Custom(Arc::new(execute_on_passengers_modifier)),
                )),
        )
        .then(
            literal("if")
                .then(
                    literal("entity").then(
                        argument("entities", EntityArgumentType::Entities)
                            .fork(
                                Redirection::Root,
                                RedirectModifier::Custom(Arc::new(execute_if_entity_modifier)),
                            )
                            .executes(NumericConditionalExecutor {
                                expected: true,
                                count: count_entities,
                            }),
                    ),
                )
                .then(
                    literal("block").then(
                        argument("pos", BlockPosArgumentType).then(
                            argument("block", BlockPredicateArgumentType)
                                .fork(
                                    Redirection::Root,
                                    RedirectModifier::Custom(Arc::new(execute_if_block_modifier)),
                                )
                                .executes(ConditionalExecutor(execute_if_block_modifier)),
                        ),
                    ),
                )
                .then(
                    literal("loaded").then(
                        argument("pos", BlockPosArgumentType)
                            .fork(
                                Redirection::Root,
                                RedirectModifier::Custom(Arc::new(execute_if_loaded_modifier)),
                            )
                            .executes(ConditionalExecutor(execute_if_loaded_modifier)),
                    ),
                )
                .then(
                    literal("dimension").then(
                        argument("dimension", ResourceKeyArgument(DIMENSION_REGISTRY))
                            .fork(
                                Redirection::Root,
                                RedirectModifier::Custom(Arc::new(execute_if_dimension_modifier)),
                            )
                            .executes(ConditionalExecutor(execute_if_dimension_modifier)),
                    ),
                )
                .then(
                    literal("biome").then(
                        argument("pos", BlockPosArgumentType).then(
                            argument("biome", ResourceOrTagArgument(BIOME_REGISTRY.clone()))
                                .fork(
                                    Redirection::Root,
                                    RedirectModifier::Custom(Arc::new(execute_if_biome_modifier)),
                                )
                                .executes(ConditionalExecutor(execute_if_biome_modifier)),
                        ),
                    ),
                )
                .then(
                    literal("blocks").then(
                        argument("start", BlockPosArgumentType).then(
                            argument("end", BlockPosArgumentType).then(
                                argument("destination", BlockPosArgumentType)
                                    .then(
                                        literal("all")
                                            .fork(
                                                Redirection::Root,
                                                RedirectModifier::Custom(Arc::new(
                                                    execute_if_blocks_all_modifier,
                                                )),
                                            )
                                            .executes(NumericConditionalExecutor {
                                                expected: true,
                                                count: |context| count_blocks_match(context, false),
                                            }),
                                    )
                                    .then(
                                        literal("masked")
                                            .fork(
                                                Redirection::Root,
                                                RedirectModifier::Custom(Arc::new(
                                                    execute_if_blocks_masked_modifier,
                                                )),
                                            )
                                            .executes(NumericConditionalExecutor {
                                                expected: true,
                                                count: |context| count_blocks_match(context, true),
                                            }),
                                    ),
                            ),
                        ),
                    ),
                )
                .then(
                    literal("score").then(
                        argument("target", ScoreHolderArgumentType::Single).then(
                            argument("targetObjective", ObjectiveArgumentType)
                                .then(literal("matches").then(add_conditional(
                                    argument("range", IntRangeArgumentType),
                                    execute_if_score_matches_modifier,
                                )))
                                .then(literal("=").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_if_score_eq_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal("<").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_if_score_lt_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal("<=").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_if_score_le_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal(">").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_if_score_gt_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal(">=").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_if_score_ge_modifier,
                                        ),
                                    ),
                                )),
                        ),
                    ),
                )
                .then(
                    literal("data")
                        .then(
                            literal("block").then(
                                argument("pos", BlockPosArgumentType).then(
                                    argument("path", NbtPathArgumentType)
                                        .fork(
                                            Redirection::Root,
                                            RedirectModifier::Custom(Arc::new(
                                                execute_if_data_block_modifier,
                                            )),
                                        )
                                        .executes(ConditionalExecutor(
                                            execute_if_data_block_modifier,
                                        )),
                                ),
                            ),
                        )
                        .then(
                            literal("entity").then(
                                argument("target", EntityArgumentType::Entity).then(
                                    argument("path", NbtPathArgumentType)
                                        .fork(
                                            Redirection::Root,
                                            RedirectModifier::Custom(Arc::new(
                                                execute_if_data_entity_modifier,
                                            )),
                                        )
                                        .executes(ConditionalExecutor(
                                            execute_if_data_entity_modifier,
                                        )),
                                ),
                            ),
                        )
                        .then(
                            literal("storage").then(
                                argument("id", IdentifierArgumentType).then(
                                    argument("path", NbtPathArgumentType)
                                        .fork(
                                            Redirection::Root,
                                            RedirectModifier::Custom(Arc::new(
                                                execute_if_data_storage_modifier,
                                            )),
                                        )
                                        .executes(ConditionalExecutor(
                                            execute_if_data_storage_modifier,
                                        )),
                                ),
                            ),
                        ),
                )
                .then(
                    literal("stopwatch").then(
                        argument("id", IdentifierArgumentType).then(
                            argument("range", FloatRangeArgumentType)
                                .fork(
                                    Redirection::Root,
                                    RedirectModifier::Custom(Arc::new(
                                        execute_if_stopwatch_modifier,
                                    )),
                                )
                                .executes(ConditionalExecutor(execute_if_stopwatch_modifier)),
                        ),
                    ),
                )
                .then(literal("predicate").then(add_conditional(
                    argument("predicate", LootPredicateArgumentType),
                    execute_if_predicate_modifier,
                )))
                .then(items_condition(true)),
        )
        .then(
            literal("unless")
                .then(
                    literal("entity").then(
                        argument("entities", EntityArgumentType::Entities)
                            .fork(
                                Redirection::Root,
                                RedirectModifier::Custom(Arc::new(execute_unless_entity_modifier)),
                            )
                            .executes(NumericConditionalExecutor {
                                expected: false,
                                count: count_entities,
                            }),
                    ),
                )
                .then(
                    literal("block").then(
                        argument("pos", BlockPosArgumentType).then(
                            argument("block", BlockPredicateArgumentType)
                                .fork(
                                    Redirection::Root,
                                    RedirectModifier::Custom(Arc::new(
                                        execute_unless_block_modifier,
                                    )),
                                )
                                .executes(ConditionalExecutor(execute_unless_block_modifier)),
                        ),
                    ),
                )
                .then(
                    literal("loaded").then(
                        argument("pos", BlockPosArgumentType)
                            .fork(
                                Redirection::Root,
                                RedirectModifier::Custom(Arc::new(execute_unless_loaded_modifier)),
                            )
                            .executes(ConditionalExecutor(execute_unless_loaded_modifier)),
                    ),
                )
                .then(
                    literal("dimension").then(
                        argument("dimension", ResourceKeyArgument(DIMENSION_REGISTRY))
                            .fork(
                                Redirection::Root,
                                RedirectModifier::Custom(Arc::new(
                                    execute_unless_dimension_modifier,
                                )),
                            )
                            .executes(ConditionalExecutor(execute_unless_dimension_modifier)),
                    ),
                )
                .then(
                    literal("biome").then(
                        argument("pos", BlockPosArgumentType).then(
                            argument("biome", ResourceOrTagArgument(BIOME_REGISTRY.clone()))
                                .fork(
                                    Redirection::Root,
                                    RedirectModifier::Custom(Arc::new(
                                        execute_unless_biome_modifier,
                                    )),
                                )
                                .executes(ConditionalExecutor(execute_unless_biome_modifier)),
                        ),
                    ),
                )
                .then(
                    literal("blocks").then(
                        argument("start", BlockPosArgumentType).then(
                            argument("end", BlockPosArgumentType).then(
                                argument("destination", BlockPosArgumentType)
                                    .then(
                                        literal("all")
                                            .fork(
                                                Redirection::Root,
                                                RedirectModifier::Custom(Arc::new(
                                                    execute_unless_blocks_all_modifier,
                                                )),
                                            )
                                            .executes(NumericConditionalExecutor {
                                                expected: false,
                                                count: |context| count_blocks_match(context, false),
                                            }),
                                    )
                                    .then(
                                        literal("masked")
                                            .fork(
                                                Redirection::Root,
                                                RedirectModifier::Custom(Arc::new(
                                                    execute_unless_blocks_masked_modifier,
                                                )),
                                            )
                                            .executes(NumericConditionalExecutor {
                                                expected: false,
                                                count: |context| count_blocks_match(context, true),
                                            }),
                                    ),
                            ),
                        ),
                    ),
                )
                .then(
                    literal("score").then(
                        argument("target", ScoreHolderArgumentType::Single).then(
                            argument("targetObjective", ObjectiveArgumentType)
                                .then(literal("matches").then(add_conditional(
                                    argument("range", IntRangeArgumentType),
                                    execute_unless_score_matches_modifier,
                                )))
                                .then(literal("=").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_unless_score_eq_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal("<").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_unless_score_lt_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal("<=").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_unless_score_le_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal(">").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_unless_score_gt_modifier,
                                        ),
                                    ),
                                ))
                                .then(literal(">=").then(
                                    argument("source", ScoreHolderArgumentType::Single).then(
                                        add_conditional(
                                            argument("sourceObjective", ObjectiveArgumentType),
                                            execute_unless_score_ge_modifier,
                                        ),
                                    ),
                                )),
                        ),
                    ),
                )
                .then(
                    literal("data")
                        .then(
                            literal("block").then(
                                argument("pos", BlockPosArgumentType).then(
                                    argument("path", NbtPathArgumentType)
                                        .fork(
                                            Redirection::Root,
                                            RedirectModifier::Custom(Arc::new(
                                                execute_unless_data_block_modifier,
                                            )),
                                        )
                                        .executes(ConditionalExecutor(
                                            execute_unless_data_block_modifier,
                                        )),
                                ),
                            ),
                        )
                        .then(
                            literal("entity").then(
                                argument("target", EntityArgumentType::Entity).then(
                                    argument("path", NbtPathArgumentType)
                                        .fork(
                                            Redirection::Root,
                                            RedirectModifier::Custom(Arc::new(
                                                execute_unless_data_entity_modifier,
                                            )),
                                        )
                                        .executes(ConditionalExecutor(
                                            execute_unless_data_entity_modifier,
                                        )),
                                ),
                            ),
                        )
                        .then(
                            literal("storage").then(
                                argument("id", IdentifierArgumentType).then(
                                    argument("path", NbtPathArgumentType)
                                        .fork(
                                            Redirection::Root,
                                            RedirectModifier::Custom(Arc::new(
                                                execute_unless_data_storage_modifier,
                                            )),
                                        )
                                        .executes(ConditionalExecutor(
                                            execute_unless_data_storage_modifier,
                                        )),
                                ),
                            ),
                        ),
                )
                .then(
                    literal("stopwatch").then(
                        argument("id", IdentifierArgumentType).then(
                            argument("range", FloatRangeArgumentType)
                                .fork(
                                    Redirection::Root,
                                    RedirectModifier::Custom(Arc::new(
                                        execute_unless_stopwatch_modifier,
                                    )),
                                )
                                .executes(ConditionalExecutor(execute_unless_stopwatch_modifier)),
                        ),
                    ),
                )
                .then(literal("predicate").then(add_conditional(
                    argument("predicate", LootPredicateArgumentType),
                    execute_unless_predicate_modifier,
                )))
                .then(items_condition(false)),
        )
        .then(
            literal("store")
                .then(store_targets(true))
                .then(store_targets(false)),
        );

    let execute_node_id = dispatcher.register(builder);

    set_redirects_to_execute(
        &mut dispatcher.tree,
        NodeId::from(execute_node_id),
        execute_node_id,
    );
}

fn set_redirects_to_execute(tree: &mut Tree, parent: NodeId, execute_id: CommandNodeId) {
    for child_id in tree.get_children(parent) {
        if let Some(redirect) = tree[child_id].redirect()
            && matches!(redirect, Redirection::Root)
            && tree[child_id].name() != "run"
        {
            tree[child_id].set_redirect(Some(Redirection::Local(NodeId::from(execute_id))));
        }
        set_redirects_to_execute(tree, child_id, execute_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use puffkin_core::command::CommandSource;
    use puffkin_protocol::java::client::play::RenderType;
    use puffkin_protocol::{BClientPacket, ClientPacket};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingTarget(AtomicUsize);

    impl ScoreboardTarget for CountingTarget {
        fn send_je<J: ClientPacket + Sync>(&self, _je_packet: &J) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn send_bedrock<B: BClientPacket + Sync>(&self, _be_packet: &B) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn objective(name: &str, criterion: &str) -> ScoreboardObjective {
        ScoreboardObjective::new(
            name,
            TextComponent::text(name.to_string()),
            RenderType::Integer,
            None,
            criterion,
        )
    }

    fn resolved_holder(name: &str) -> ResolvedScoreHolder {
        ResolvedScoreHolder {
            name: name.to_string(),
            display_name: None,
        }
    }

    #[test]
    fn store_modes_keep_command_result_separate_from_success() {
        for (result, expected_result, expected_success) in [
            (ReturnValue::Success(42), 42, 1),
            (ReturnValue::Success(0), 0, 1),
            (ReturnValue::Success(-7), -7, 1),
            (ReturnValue::Failure, 0, 0),
        ] {
            assert_eq!(stored_amount(result, true), expected_result);
            assert_eq!(stored_amount(result, false), expected_success);
        }
    }

    #[test]
    fn store_score_registers_result_and_success_syntax() {
        let mut dispatcher = CommandDispatcher::new();
        let registry = PermissionRegistry::default();
        register(&mut dispatcher, &registry);
        crate::time::register(&mut dispatcher, &registry);
        let source = Arc::new(CommandSource::dummy());

        for mode in ["result", "success"] {
            let input =
                format!("execute store {mode} score holder objective run time query daytime");
            let parsed = dispatcher.parse_input(&input, &source);
            assert!(parsed.errors.is_empty(), "{input}: {:?}", parsed.errors);
            assert_eq!(parsed.reader.remaining_length(), 0, "{input}");
            assert!(
                parsed
                    .context
                    .build(&input)
                    .get_last_child()
                    .command
                    .is_some(),
                "{input}"
            );
        }
    }

    #[test]
    fn store_data_and_bossbar_register_every_target_syntax() {
        let mut dispatcher = CommandDispatcher::new();
        let registry = PermissionRegistry::default();
        register(&mut dispatcher, &registry);
        crate::time::register(&mut dispatcher, &registry);
        let source = Arc::new(CommandSource::dummy());

        for target in [
            "storage minecraft:test path.to.value int 1",
            "storage minecraft:test path byte 0.5",
            "block 0 64 0 Items[0].count short -2.5",
            "entity @s Health float 1",
            "bossbar minecraft:test value",
            "bossbar minecraft:test max",
        ] {
            let input = format!("execute store result {target} run time query daytime");
            let parsed = dispatcher.parse_input(&input, &source);
            assert!(parsed.errors.is_empty(), "{input}: {:?}", parsed.errors);
            assert_eq!(parsed.reader.remaining_length(), 0, "{input}");
        }
    }

    #[test]
    fn store_number_types_narrow_like_java_casts() {
        assert_eq!(
            StoreNumberType::Short.create_tag(40000, 1.0),
            NbtTag::Short(-25536)
        );
        assert_eq!(
            StoreNumberType::Byte.create_tag(200, 1.0),
            NbtTag::Byte(-56)
        );
        assert_eq!(StoreNumberType::Int.create_tag(7, 0.5), NbtTag::Int(3));
        assert_eq!(StoreNumberType::Int.create_tag(-7, 0.5), NbtTag::Int(-3));
        assert_eq!(
            StoreNumberType::Double.create_tag(3, 0.1),
            NbtTag::Double(3.0 * 0.1)
        );
        assert_eq!(
            StoreNumberType::Long.create_tag(i32::MAX, 4.0),
            NbtTag::Long(i64::from(i32::MAX) * 4)
        );
    }

    #[test]
    fn score_store_writes_result_values_to_every_resolved_holder() {
        let mut scoreboard = Scoreboard::new();
        scoreboard.add_objective(&NoTarget, objective("dummy", "dummy"));
        let holders = [resolved_holder("first"), resolved_holder("second")];
        let objective = scoreboard.get_objective("dummy").unwrap().clone();

        for value in [42, 0, -7] {
            write_stored_score(&mut scoreboard, &NoTarget, &holders, &objective, value).unwrap();
            for holder in &holders {
                assert_eq!(
                    scoreboard
                        .get_score(&holder.name, "dummy")
                        .map(|score| score.value.0),
                    Some(value)
                );
            }
        }
    }

    #[test]
    fn readonly_score_store_inserts_only_the_first_missing_zero_and_fails() {
        let mut scoreboard = Scoreboard::new();
        scoreboard.add_objective(&NoTarget, objective("health", "health"));
        scoreboard.add_objective(&NoTarget, objective("dummy", "dummy"));
        let holders = [resolved_holder("missing"), resolved_holder("later")];
        let target = CountingTarget(AtomicUsize::new(0));
        let health = scoreboard.get_objective("health").unwrap().clone();

        let error =
            write_stored_score(&mut scoreboard, &target, &holders, &health, 42).unwrap_err();
        assert!(error.is(&READ_ONLY_STORE_ERROR));
        assert_eq!(
            scoreboard.get_score("missing", "health").map(|s| s.value.0),
            Some(0)
        );
        assert_eq!(scoreboard.get_score("later", "health"), None);
        assert_eq!(target.0.load(Ordering::Relaxed), 0);

        scoreboard.set_score_value(&NoTarget, "existing", "health", 7);
        let error = write_stored_score(
            &mut scoreboard,
            &target,
            &[resolved_holder("existing"), resolved_holder("later")],
            &health,
            42,
        )
        .unwrap_err();
        assert!(error.is(&READ_ONLY_STORE_ERROR));
        assert_eq!(
            scoreboard
                .get_score("existing", "health")
                .map(|s| s.value.0),
            Some(7)
        );
        assert_eq!(scoreboard.get_score("later", "health"), None);
        assert_eq!(target.0.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn score_store_ignores_an_objective_the_command_removed() {
        let mut scoreboard = Scoreboard::new();
        scoreboard.add_objective(&NoTarget, objective("dummy", "dummy"));
        let captured = scoreboard.get_objective("dummy").unwrap().clone();
        let holders = [resolved_holder("holder")];
        scoreboard.remove_objective(&NoTarget, "dummy");

        write_stored_score(&mut scoreboard, &NoTarget, &holders, &captured, 42).unwrap();
        assert_eq!(scoreboard.get_score("holder", "dummy"), None);
    }

    #[test]
    fn score_lookup_distinguishes_missing_objectives_and_scores() {
        let mut scoreboard = Scoreboard::new();
        let error = get_score_value(&scoreboard, "#target", "missing").unwrap_err();
        let message = serde_json::to_value(error.message).unwrap();
        assert_eq!(
            message["translate"],
            translation::java::ARGUMENTS_OBJECTIVE_NOTFOUND
        );
        assert_eq!(message["with"][0]["text"], "missing");

        for criterion in ["dummy", "health"] {
            scoreboard.add_objective(
                &NoTarget,
                ScoreboardObjective::new(
                    criterion,
                    TextComponent::text(criterion),
                    RenderType::Integer,
                    None,
                    criterion,
                ),
            );
            assert_eq!(
                get_score_value(&scoreboard, "#target", criterion).unwrap(),
                None
            );
            assert!(scoreboard.get_score("#target", criterion).is_none());
            for value in [0, -7, i32::MAX] {
                scoreboard.set_score_value(&NoTarget, "#target", criterion, value);
                assert_eq!(
                    get_score_value(&scoreboard, "#target", criterion).unwrap(),
                    Some(value)
                );
            }
        }
    }

    #[test]
    fn add_conditionals_accept_single_score_holders() {
        let mut dispatcher = CommandDispatcher::new();
        register(&mut dispatcher, &PermissionRegistry::default());
        let source = Arc::new(CommandSource::dummy());
        for condition in ["if", "unless"] {
            for holder in ["Fake", "#temp", "$x", "@s", "@e[limit=1]"] {
                for comparison in [
                    "matches 1..",
                    "= @s other",
                    "< @e[limit=1] other",
                    "<= $reference other",
                    "> #reference other",
                    ">= Fake other",
                ] {
                    let input = format!("execute {condition} score {holder} test {comparison}");
                    let result = dispatcher.parse_input(&input, &source);
                    assert!(result.errors.is_empty(), "{input}: {:?}", result.errors);
                    assert_eq!(result.reader.remaining_length(), 0, "{input}");
                    assert!(result.context.build(&input).command.is_some(), "{input}");
                }
            }
        }
    }

    #[test]
    fn add_conditionals_reject_multiple_holder_selectors() {
        let mut dispatcher = CommandDispatcher::new();
        register(&mut dispatcher, &PermissionRegistry::default());
        let source = Arc::new(CommandSource::dummy());
        for condition in ["if", "unless"] {
            for arguments in [
                "@a test matches 1",
                "@e test matches 1",
                "Fake test = @a other",
                "@s test >= @e other",
            ] {
                let input = format!("execute {condition} score {arguments}");
                let result = dispatcher.parse_input(&input, &source);
                assert!(!result.errors.is_empty(), "{input}");
            }
        }
    }

    #[tokio::test]
    async fn positioned_over_reads_the_given_heightmap() {
        let folder = tempfile::tempdir().unwrap();
        let world = crate::test_support::world(&folder);
        let chunk = puffkin_world::chunk::ChunkData::empty_sync(0, 0);
        for (x, y, block) in [
            (2, 63, puffkin_data::Block::STONE),
            (2, 70, puffkin_data::Block::OAK_LEAVES),
            (3, 60, puffkin_data::Block::STONE),
            (3, 62, puffkin_data::Block::WATER),
        ] {
            chunk.set_block_absolute_y(x, y, 4, block.default_state.id);
        }
        world.level.loaded_chunks.insert(Vector2::new(0, 0), chunk);

        let mut dispatcher = CommandDispatcher::new();
        register(&mut dispatcher, &PermissionRegistry::default());
        let surface = |heightmap: &str, x: f64| {
            let mut source = CommandSource::dummy();
            source.world = Some(world.clone());
            source.position = puffkin_util::math::vector3::Vector3::new(x, -100.0, 4.5);
            let input = format!("execute positioned over {heightmap}");
            let parsed = dispatcher.parse_input(&input, &Arc::new(source));
            assert!(parsed.errors.is_empty(), "{input}: {:?}", parsed.errors);
            let context = parsed.context.build(&input);
            let mut last = &context;
            while let Some(child) = &last.child {
                last = child;
            }
            execute_positioned_over_modifier(last)
                .ok()
                .map(|sources| sources[0].position.y)
        };

        assert_eq!(surface("world_surface", 2.5), Some(71.0));
        assert_eq!(surface("motion_blocking_no_leaves", 2.5), Some(64.0));
        assert_eq!(surface("motion_blocking", 3.5), Some(63.0));
        assert_eq!(surface("ocean_floor", 3.5), Some(61.0));
        assert_eq!(
            surface("world_surface", 1.5),
            Some(f64::from(world.dimension.min_y))
        );
        assert_eq!(surface("world_surface", 100.5), None);

        let source = Arc::new(CommandSource::dummy());
        let worldgen = "execute positioned over ocean_floor_wg";
        assert!(!dispatcher.parse_input(worldgen, &source).errors.is_empty());

        world.level.shutdown().await;
    }
}
