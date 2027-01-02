use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockId, BlockState};

use puffkin_data::BlockStateId;
use puffkin_util::math::position::BlockPos;
use puffkin_util::random::RandomGenerator;

use crate::enchantment::EnchantmentHelper;
use crate::entity::block_effects::InsideBlockEffects;
use crate::entity::experience_orb::ExperienceOrbEntity;
use crate::entity::player::Player;
use crate::world::World;
use crate::world::game_event::GameEventContext;
use crate::world::loot::LootContextParameters;
use std::cell::Cell;
use std::sync::Arc;

pub mod common;
pub mod entities;
pub mod fluid;
pub mod placement;
pub mod registry;
pub mod viewer;

pub use crate::block::registry::BlockActionResult;
use crate::entity::EntityBase;
use crate::server::Server;
use puffkin_data::BlockDirection;
use puffkin_data::block_rotation::{Mirror, Rotation};
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::game_event::GameEvent;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::sound::{Sound, SoundCategory};
use puffkin_inventory::Inventory;
use puffkin_inventory::screen_handler::ScreenHandlerFactory;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::tick::TickSpeed;
use puffkin_world::world::{BlockAccessor, BlockFlags, ShapeUpdateLevel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathComputationType {
    Land,
    Water,
    Air,
}

pub trait BlockMetadata {
    fn ids() -> Box<[BlockId]>;
}

pub trait FluidMetadata {
    fn ids() -> Box<[u16]>;
}

/// Vanilla `new ItemStack(block)`, or `None` for blocks without an item.
#[must_use]
pub fn block_item_stack(block: &Block) -> Option<ItemStack> {
    (block.item_id != 0)
        .then(|| Item::from_id(block.item_id))
        .flatten()
        .map(|item| ItemStack::new(1, item))
}

pub trait BlockBehaviour: Send + Sync {
    /// Whether the scheduled ticks of this block can follow `puffkin:redstone_tick_rate`.
    fn tick_speed(&self) -> TickSpeed {
        TickSpeed::Game
    }

    fn is_valid_bonemeal_target(&self, _args: BonemealArgs<'_>) -> bool {
        false
    }

    fn is_bonemeal_success(&self, _args: BonemealArgs<'_>) -> bool {
        true
    }

    fn perform_bonemeal(&self, _args: BonemealArgs<'_>) {}

    fn normal_use(&self, _args: NormalUseArgs<'_>) -> BlockActionResult {
        BlockActionResult::Pass
    }

    fn get_screen_handler_factory(
        &self,
        _args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        None
    }

    fn use_with_item(&self, _args: UseWithItemArgs<'_>) -> BlockActionResult {
        BlockActionResult::PassToDefaultBlockAction
    }

    /// Vanilla `entityInside`.
    fn on_entity_collision(&self, args: OnEntityCollisionArgs<'_>) {
        args.effects.ignore();
    }

    fn on_projectile_hit(&self, _args: OnProjectileHitArgs<'_>) {}

    /// Called when an entity is standing on / walking over the top face of this block.
    fn on_entity_step(&self, args: OnEntityStepArgs<'_>) {
        args.ignored.set(true);
    }

    fn should_drop_items_on_explosion(&self) -> bool {
        true
    }

    /// Called before loot callbacks on destructive explosions. A block can commit
    /// its own removal here if teardown depends on the outgoing block entity.
    fn remove_on_explosion(
        &self,
        _args: &ExplodeArgs<'_>,
        _state: BlockStateId,
    ) -> ExplosionRemoval {
        ExplosionRemoval::Default
    }

    fn explode(&self, _args: ExplodeArgs<'_>) {}

    /// Handles the block event, which is an event specific to a block with an integer ID and data.
    ///
    /// returns whether the event was handled successfully
    fn on_synced_block_event(&self, _args: OnSyncedBlockEventArgs<'_>) -> bool {
        false
    }

    /// getPlacementState in source code
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        args.block.default_state.id
    }

    /// Vanilla `getCloneItemStack`: the stack pick block gives for this block.
    fn get_clone_item_stack(&self, block: &Block, _state_id: BlockStateId) -> Option<ItemStack> {
        block_item_stack(block)
    }

    fn random_tick(&self, _args: RandomTickArgs<'_>) {}

    fn can_place_at(&self, _args: CanPlaceAtArgs<'_>) -> bool {
        true
    }

    fn can_update_at(&self, _args: CanUpdateAtArgs<'_>) -> bool {
        false
    }

    /// Vanilla `BlockBehaviour.onPlace` also runs when only properties change.
    fn on_state_placed(&self, args: PlacedArgs<'_>) {
        if args.old_state_id.to_block() != args.block {
            self.placed(args);
        }
    }

    /// Called when a different block replaces the previous one.
    fn placed(&self, _args: PlacedArgs<'_>) {}

    fn player_placed(&self, _args: PlayerPlacedArgs<'_>) {}

    fn on_landed_upon(&self, args: OnLandedUponArgs<'_>) {
        let reduced_fall_distance =
            args.fall_distance * f64::from(1.0 - args.block.fall_distance_reduction);
        args.entity
            .cause_fall_damage(args.entity, reduced_fall_distance, 1.0);
    }

    /// Vanilla `bounceOn`: after an entity bounced off this block. The bounce itself comes from
    /// the block's `bounce_restitution`.
    fn bounce_on(&self, _args: BounceOnArgs<'_>) {}

    /// Vanilla `PistonStructureResolver.isSticky`: pulls its neighbours along when moved.
    fn is_sticky(&self) -> bool {
        false
    }

    /// This block's side of vanilla `PistonStructureResolver.canStickToEachOther`.
    fn can_stick_to(&self, _other: &Block) -> bool {
        true
    }

    /// Vanilla `PistonMovingBlockEntity.moveCollidedEntities`: launches the entities a piston
    /// pushes it into.
    fn launches_entities_when_moved(&self) -> bool {
        false
    }

    /// Vanilla `PistonMovingBlockEntity.isStickyForEntities`: drags the entities on top along.
    fn is_sticky_for_entities(&self) -> bool {
        false
    }

    /// Called when a player starts digging this block, except in creative.
    fn attack(&self, _args: AttackArgs<'_>) {}

    /// Vanilla `Block.playerWillDestroy`: runs before the block a player broke is removed.
    /// Returns the state the break goes on with.
    fn player_will_destroy(&self, args: PlayerWillDestroyArgs<'_>) -> &'static BlockState {
        args.state
    }

    fn broken(&self, _args: BrokenArgs<'_>) {}

    fn on_neighbor_update(&self, _args: OnNeighborUpdateArgs<'_>) {}

    /// Called if a block state is replaced or it replaces another state
    fn prepare(&self, _args: PrepareArgs<'_>) {}

    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        args.state_id
    }

    fn on_scheduled_tick(&self, _args: OnScheduledTickArgs<'_>) {}

    /// Vanilla `Block.handlePrecipitation`: rain or snow fell onto this block.
    fn handle_precipitation(&self, _args: HandlePrecipitationArgs<'_>) {}

    /// Vanilla `WorldlyContainerHolder.getContainer`: the container of a block that has no block
    /// entity.
    fn get_container(&self, _args: GetContainerArgs<'_>) -> Option<Arc<dyn Inventory>> {
        None
    }

    fn should_changed_state_keep_block_entity(&self, _old_block: &Block) -> bool {
        false
    }

    fn on_state_replaced(&self, _args: OnStateReplacedArgs<'_>) {}

    /// Sides where redstone connects to
    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        false
    }

    /// Weak redstone power, aka. block that should be powered needs to be directly next to the source block
    fn get_weak_redstone_power(&self, _args: GetRedstonePowerArgs<'_>) -> u8 {
        0
    }

    /// Strong redstone power. this can power a block that then gives power
    fn get_strong_redstone_power(&self, _args: GetRedstonePowerArgs<'_>) -> u8 {
        0
    }

    fn collect_pick_item_components(&self, _state_id: BlockStateId, _stack: &mut ItemStack) {}

    fn get_comparator_output(&self, _args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        None
    }

    fn get_inside_collision_shape(&self, _args: GetInsideCollisionShapeArgs<'_>) -> BoundingBox {
        BoundingBox::full_block()
    }

    /// Whether entities in the way stop this block from being placed. `false` stands for an
    /// empty vanilla `getCollisionShape` in a placement context.
    fn has_placement_collision(&self) -> bool {
        true
    }

    fn mirror(&self, block: &Block, state_id: BlockStateId, mirror: Mirror) -> &'static BlockState {
        block.mirror(state_id, mirror)
    }

    fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        block.rotate(state_id, rotation)
    }

    fn is_pathfindable(&self, state: &BlockState, computation_type: PathComputationType) -> bool {
        match computation_type {
            PathComputationType::Water => puffkin_data::fluid::Fluid::of_block_state(state.id)
                .has_tag(&tag::Fluid::MINECRAFT_WATER),
            PathComputationType::Land | PathComputationType::Air => !state.is_full_cube(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct BonemealArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub state_id: BlockStateId,
}

pub struct NormalUseArgs<'a> {
    pub server: &'a Server,
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub player: &'a Arc<Player>,
    pub hit: &'a BlockHitResult<'a>,
}

#[derive(Clone, Copy)]
pub struct GetScreenHandlerFactoryArgs<'a> {
    pub server: &'a Server,
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub player: &'a Arc<Player>,
}

pub struct UseWithItemArgs<'a> {
    pub server: &'a Server,
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub player: &'a Arc<Player>,
    pub hit: &'a BlockHitResult<'a>,
    pub item_stack: &'a mut ItemStack,
    pub equipment_slot: &'a EquipmentSlot,
}

pub struct BlockHitResult<'a> {
    pub face: &'a BlockDirection,
    pub cursor_pos: &'a Vector3<f32>,
}

impl BlockHitResult<'_> {
    /// Vanilla `SelectableSlotContainer.getHitSlot`.
    #[must_use]
    pub fn get_hit_slot(
        &self,
        block_facing: puffkin_data::block_properties::HorizontalFacing,
        rows: usize,
        columns: usize,
    ) -> Option<usize> {
        use puffkin_data::block_properties::HorizontalFacing;

        let hit_direction = self.face.to_horizontal_facing()?;
        if block_facing != hit_direction {
            return None;
        }
        let (rel_x, rel_y) = match hit_direction {
            HorizontalFacing::North => (1.0 - self.cursor_pos.x, self.cursor_pos.y),
            HorizontalFacing::South => (self.cursor_pos.x, self.cursor_pos.y),
            HorizontalFacing::West => (self.cursor_pos.z, self.cursor_pos.y),
            HorizontalFacing::East => (1.0 - self.cursor_pos.z, self.cursor_pos.y),
        };
        let row = Self::selectable_slot_section(1.0 - rel_y, rows);
        let column = Self::selectable_slot_section(rel_x, columns);
        Some(column + row * columns)
    }

    fn selectable_slot_section(relative_coordinate: f32, max_sections: usize) -> usize {
        let targeted_pixel = relative_coordinate * 16.0;
        let section_size = 16.0 / (max_sections as f32);
        ((targeted_pixel / section_size).floor() as isize).clamp(0, max_sections as isize - 1)
            as usize
    }
}

pub struct OnEntityCollisionArgs<'a> {
    pub server: &'a Server,
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub entity: &'a dyn EntityBase,
    /// Fire, freezing and extinguishing go here, so that they apply in the right order.
    pub effects: &'a mut InsideBlockEffects,
    /// Whether the entity ends up in the block or passed all the way through.
    pub is_precise: bool,
}

pub struct OnProjectileHitArgs<'a> {
    pub server: &'a Server,
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub projectile: &'a dyn EntityBase,
    pub hit_pos: &'a Vector3<f64>,
}

pub struct OnEntityStepArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub entity: &'a dyn EntityBase,
    /// Set by blocks that do nothing when somebody steps on them.
    pub ignored: &'a Cell<bool>,
}

pub enum ExplosionRemoval {
    /// Let the explosion remove the block after computing its drops.
    Default,
    /// The original block is gone. Keep its drops and any replacement.
    Removed,
    /// The original block changed before removal. Discard its drops.
    Skip,
}

pub struct ExplodeArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub explosion: &'a crate::world::Explosion<'a>,
}

pub struct OnSyncedBlockEventArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub r#type: u8,
    pub data: u8,
}

/// Protocol-agnostic placement context for `can_place_at`, `can_update_at`, and `on_place`.
#[derive(Clone, Copy, Debug)]
pub struct BlockPlaceContext {
    pub clicked_pos: BlockPos,
    pub clicked_face: BlockDirection,
    pub cursor_pos: Vector3<f32>,
    /// Vanilla `isInside`: the click came from inside the clicked block.
    pub inside_block: bool,
}

pub struct OnPlaceArgs<'a> {
    pub server: &'a Server,
    pub world: &'a World,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub direction: BlockDirection,
    pub player: &'a Player,
    pub replacing: BlockIsReplacing,
    pub place_context: &'a BlockPlaceContext,
}

pub struct RandomTickArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub position: &'a BlockPos,
}

pub struct CanPlaceAtArgs<'a> {
    pub server: Option<&'a Server>,
    pub world: Option<&'a World>,
    pub block_accessor: &'a dyn BlockAccessor,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub direction: Option<BlockDirection>,
    pub player: Option<&'a Player>,
    pub place_context: Option<&'a BlockPlaceContext>,
}

pub struct CanUpdateAtArgs<'a> {
    pub world: &'a World,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub position: &'a BlockPos,
    pub direction: BlockDirection,
    pub player: &'a Player,
    pub place_context: &'a BlockPlaceContext,
}

pub struct PlacedArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub old_state_id: BlockStateId,
    pub position: &'a BlockPos,
    pub notify: bool,
}

pub struct PlayerPlacedArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub position: &'a BlockPos,
    pub direction: BlockDirection,
    pub player: &'a Player,
}

pub struct OnLandedUponArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub fall_distance: f64,
    pub entity: &'a dyn EntityBase,
}

pub struct BounceOnArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub entity: &'a dyn EntityBase,
    pub fall_distance: f64,
}

pub struct AttackArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub player: &'a Arc<Player>,
}

pub struct PlayerWillDestroyArgs<'a> {
    pub world: &'a Arc<World>,
    pub position: &'a BlockPos,
    pub state: &'static BlockState,
    pub player: &'a Arc<Player>,
}

pub struct HandlePrecipitationArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub state_id: BlockStateId,
    pub is_rain: bool,
}

pub struct GetContainerArgs<'a> {
    pub world: &'a Arc<World>,
    pub position: &'a BlockPos,
    pub state_id: BlockStateId,
}

pub struct BrokenArgs<'a> {
    pub block: &'a Block,
    pub player: &'a Arc<Player>,
    pub position: &'a BlockPos,
    pub server: &'a Server,
    pub world: &'a Arc<World>,
    pub state: &'a BlockState,
}

pub struct OnNeighborUpdateArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub position: &'a BlockPos,
    pub source_block: &'a Block,
    pub notify: bool,
}

pub struct PrepareArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub position: &'a BlockPos,
    pub flags: BlockFlags,
}

pub struct GetStateForNeighborUpdateArgs<'a> {
    pub level: &'a dyn ShapeUpdateLevel,
    /// The world, unless the block is still being generated.
    pub world: Option<&'a Arc<World>>,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub position: &'a BlockPos,
    pub direction: BlockDirection,
    pub neighbor_position: &'a BlockPos,
    pub neighbor_state_id: BlockStateId,
}

pub struct OnScheduledTickArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub state_id: BlockStateId,
    pub position: &'a BlockPos,
}

pub struct OnStateReplacedArgs<'a> {
    pub world: &'a Arc<World>,
    pub block: &'a Block,
    pub old_state_id: BlockStateId,
    pub position: &'a BlockPos,
    pub moved: bool,
    /// The flags of the change that removed the block.
    pub flags: BlockFlags,
}

pub struct EmitsRedstonePowerArgs<'a> {
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub direction: BlockDirection,
}

pub struct GetRedstonePowerArgs<'a> {
    pub world: &'a World,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub direction: BlockDirection,
}

pub struct GetComparatorOutputArgs<'a> {
    pub world: &'a World,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    /// Face of this block that the reading comparator sits against.
    pub direction: BlockDirection,
}

pub struct GetInsideCollisionShapeArgs<'a> {
    pub world: &'a World,
    pub block: &'a Block,
    pub state: &'a BlockState,
    pub position: &'a BlockPos,
    pub entity: &'a dyn EntityBase,
}

/// A queued block event. Vanilla `BlockEventData`: it only runs if `block` is still at `pos`.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockEvent {
    pub pos: BlockPos,
    pub block: BlockId,
    pub r#type: u8,
    pub data: u8,
}

/// Rolls the block's loot table and fires `BlockDropItemEvent`, without spawning anything.
pub fn collect_loot(
    world: &Arc<World>,
    block: &Block,
    pos: &BlockPos,
    params: &LootContextParameters,
) -> Vec<ItemStack> {
    finish_loot(
        world,
        block,
        pos,
        params.tool.as_ref(),
        roll_loot(world, block, params),
        None,
    )
}

/// Evaluate predicates against the live block without firing drop callbacks.
///
/// A block that a pack adds without a loot table drops what its base does, and itself instead of
/// the base.
pub fn roll_loot(
    world: &Arc<World>,
    block: &Block,
    params: &LootContextParameters,
) -> Vec<ItemStack> {
    let loot_table = |block: &Block| block.loot_table.and_then(|key| world.get_loot_table(key));
    let own = loot_table(block);
    let is_of_base = own.is_none() && block.custom.is_some();
    let Some(loot_table) = own.or_else(|| loot_table(block.base())) else {
        return Vec::new();
    };
    let params = LootContextParameters {
        world: Some(world),
        block_state: params.block_state.map(|state| {
            if is_of_base {
                state.id.base().to_state()
            } else {
                state
            }
        }),
        tool: Some(
            params
                .tool
                .clone()
                .unwrap_or_else(|| ItemStack::EMPTY.clone()),
        ),
        ..params.clone()
    };
    let mut items = crate::world::loot::generate_loot_from_handle(&loot_table, 0, &params);
    if is_of_base && let Some(own) = Item::from_id(block.item_id) {
        for stack in &mut items {
            if stack.item.id == block.base().item_id {
                stack.item = own;
            }
        }
    }
    items
}

pub fn finish_loot(
    world: &Arc<World>,
    block: &Block,
    pos: &BlockPos,
    tool: Option<&ItemStack>,
    mut items: Vec<ItemStack>,
    player: Option<&Arc<Player>>,
) -> Vec<ItemStack> {
    if items.is_empty() {
        return items;
    }
    // Before the event, so that drop listeners see the components and can change them.
    if let Some(block_entity) = world.get_block_entity(pos) {
        for stack in &mut items {
            if block_entity.is_loot_item(block, stack) {
                block_entity.collect_loot_components(stack, tool);
            }
        }
    }
    fire_block_drop_event(world, pos, items, player)
}

pub(crate) fn fire_block_drop_event(
    world: &Arc<World>,
    pos: &BlockPos,
    items: Vec<ItemStack>,
    player: Option<&Arc<Player>>,
) -> Vec<ItemStack> {
    let Some(server) = world.server.upgrade().filter(|_| !items.is_empty()) else {
        return items;
    };
    let event = crate::plugin::block::block_drop_item::BlockDropItemEvent::new(
        *pos,
        world.clone(),
        player.cloned(),
        items,
    );
    let event = server.plugin_manager.fire_blocking(&server, event);
    if event.cancelled {
        Vec::new()
    } else {
        event.items
    }
}

pub fn drop_loot(
    world: &Arc<World>,
    block: &Block,
    pos: &BlockPos,
    experience: bool,
    params: &LootContextParameters,
) {
    let items = roll_loot(world, block, params);
    drop_rolled_loot(world, block, pos, experience, params, items, None);
}

pub fn drop_rolled_loot(
    world: &Arc<World>,
    block: &Block,
    pos: &BlockPos,
    experience: bool,
    params: &LootContextParameters,
    items: Vec<ItemStack>,
    player: Option<&Arc<Player>>,
) {
    for stack in finish_loot(world, block, pos, params.tool.as_ref(), items, player) {
        world.drop_stack(pos, stack);
    }

    if experience && block.works_like(&Block::SPAWNER) {
        common::spawner::spawn_after_break(world, pos);
        return;
    }

    if experience && let Some(experience) = &block.experience {
        let mut random = RandomGenerator::Shared(world.random().clone());
        let mut amount = experience.experience.get(&mut random);
        if let Some(tool) = &params.tool {
            let params = LootContextParameters::for_item(world, tool);
            amount = EnchantmentHelper::modify_value(tool, amount as f32, &params, |effects| {
                effects.block_experience
            }) as i32;
        }
        pop_experience(world, pos, amount);
    }
}

fn pop_experience(world: &Arc<World>, pos: &BlockPos, amount: i32) {
    if amount <= 0 {
        return;
    }
    let mut event =
        crate::plugin::block::block_exp::BlockExpEvent::new(*pos, world.clone(), amount);
    if let Some(server) = world.server.upgrade() {
        event = server.plugin_manager.fire_blocking(&server, event);
    }
    if event.exp > 0 {
        ExperienceOrbEntity::spawn(world, pos.to_centered_f64(), event.exp as u32);
    }
}

/// Plays the sound of a block `player` opened or closed, except to `player`, who predicts it.
pub fn play_block_toggle_sound_expect(
    world: &World,
    player: &Player,
    sound: Sound,
    position: &BlockPos,
) {
    let pitch = world.random().next_f32() * 0.1 + 0.9;
    world.play_sound_raw_expect(
        player,
        sound as u16,
        SoundCategory::Blocks,
        &position.to_centered_f64(),
        1.0,
        pitch,
    );
}

/// Vanilla `BlockBehaviour.getDestroyProgress`.
pub(crate) const DIVISOR_WITH_TOOL: f32 = 30.0;
pub(crate) const DIVISOR_WITHOUT_TOOL: f32 = 100.0;

/// The part of the block that the player breaks in a tick, without the rules of plugins.
pub fn calc_block_breaking(player: &Player, state: &BlockState, block: &'static Block) -> f32 {
    let hardness = block.hardness;
    #[expect(clippy::float_cmp)]
    if hardness == -1.0 {
        // unbreakable
        return 0.0;
    }
    let i = if player.can_harvest(state, block) {
        DIVISOR_WITH_TOOL
    } else {
        DIVISOR_WITHOUT_TOOL
    };

    player.get_mining_speed(block) / hardness / i
}

#[derive(PartialEq, Eq, Debug)]
pub enum BlockIsReplacing {
    Itself(BlockStateId),
    Water(u8),
    Other,
    None,
}

impl BlockIsReplacing {
    #[must_use]
    /// Returns true if the block was a water source block.
    pub const fn water_source(&self) -> bool {
        match self {
            // Level 0 means the water is a source block
            Self::Water(level) => *level == 0,
            _ => false,
        }
    }
}

/// Tolerance of vanilla's `Shapes`.
const SHAPE_EPSILON: f64 = 1.0e-7;

/// Vanilla `Block.isExceptionForConnection`.
#[must_use]
pub fn is_exception_for_connection(block: &Block) -> bool {
    block.has_tag(&tag::Block::MINECRAFT_LEAVES)
        || block.works_like(&Block::BARRIER)
        || block.works_like(&Block::CARVED_PUMPKIN)
        || block.works_like(&Block::JACK_O_LANTERN)
        || block.works_like(&Block::MELON)
        || block.works_like(&Block::PUMPKIN)
        || block.has_tag(&tag::Block::MINECRAFT_SHULKER_BOXES)
}

/// Vanilla `BlockState.isFaceSturdy` for the `state` at `pos`. That of a block that a piston moves
/// depends on how far it has come.
#[must_use]
pub fn is_face_sturdy(
    block_accessor: &dyn BlockAccessor,
    pos: &BlockPos,
    state: &BlockState,
    direction: BlockDirection,
) -> bool {
    state.is_side_solid(direction)
        || Block::from_state_id(state.id) == &Block::MOVING_PISTON
            && BlockState::collision_shape_is_face_full(
                block_accessor
                    .moving_piston_collision_shapes(pos)
                    .into_iter(),
                direction,
            )
}

/// Whether one of the `boxes` covers the pixel at `cell_x` and `cell_z`, seen from above.
fn covers_pixel(boxes: &[BoundingBox], cell_x: i32, cell_z: i32) -> bool {
    let x = f64::from(cell_x) / 16.0;
    let z = f64::from(cell_z) / 16.0;
    boxes.iter().any(|shape| {
        shape.min.x <= x + SHAPE_EPSILON
            && shape.max.x >= x + 1.0 / 16.0 - SHAPE_EPSILON
            && shape.min.z <= z + SHAPE_EPSILON
            && shape.max.z >= z + 1.0 / 16.0 - SHAPE_EPSILON
    })
}

/// Vanilla `Block.canSupportCenter`, for the top and the bottom face.
#[must_use]
pub fn can_support_center(
    block_accessor: &dyn BlockAccessor,
    pos: &BlockPos,
    direction: BlockDirection,
) -> bool {
    let (block, state) = block_accessor.get_block_and_state(pos);
    if direction == BlockDirection::Down
        && block.has_tag(&tag::Block::MINECRAFT_UNSTABLE_BOTTOM_CENTER)
    {
        return false;
    }
    if block == &Block::MOVING_PISTON {
        let mut shapes = block_accessor.moving_piston_collision_shapes(pos);
        if direction == BlockDirection::Down {
            shapes.retain(|shape| shape.min.y <= SHAPE_EPSILON && shape.max.y > SHAPE_EPSILON);
        } else {
            shapes.retain(reaches_top);
        }
        return (7..9).all(|x| (7..9).all(|z| covers_pixel(&shapes, x, z)));
    }
    state.is_center_solid(direction)
}

fn reaches_top(shape: &BoundingBox) -> bool {
    shape.min.y < 1.0 - SHAPE_EPSILON && shape.max.y >= 1.0 - SHAPE_EPSILON
}

/// Vanilla `Block.canSupportRigidBlock`: the outer 2 pixels of the top face are solid.
#[must_use]
pub fn can_support_rigid_block(block_accessor: &dyn BlockAccessor, pos: &BlockPos) -> bool {
    let (block, state) = block_accessor.get_block_and_state(pos);
    if state.is_side_solid(BlockDirection::Up) {
        return true;
    }
    // Their `getBlockSupportShape` leaves the top open. Other blocks use the collision shape.
    if block.has_tag(&tag::Block::MINECRAFT_LEAVES) || block.works_like(&Block::CHORUS_FLOWER) {
        return false;
    }
    let mut top_boxes = if block == &Block::MOVING_PISTON {
        block_accessor.moving_piston_collision_shapes(pos)
    } else {
        state.get_block_collision_shapes().collect()
    };
    top_boxes.retain(reaches_top);
    if top_boxes.is_empty() {
        return false;
    }
    // Check that the union of top-face collision boxes covers the outer 2-pixel rim.
    (0..16).all(|x| {
        (0..16)
            .all(|z| (2..14).contains(&x) && (2..14).contains(&z) || covers_pixel(&top_boxes, x, z))
    })
}

/// Vanilla `AbstractContainerMenu.getRedstoneSignalFromBlockEntity`: read a block
/// entity's own inventory as a comparator would.
#[must_use]
pub fn container_comparator_output(args: &GetComparatorOutputArgs<'_>) -> Option<u8> {
    let inventory = args
        .world
        .get_block_entity(args.position)?
        .get_inventory()?;
    Some(calculate_comparator_output(inventory.as_ref()))
}

pub fn calculate_comparator_output(inventory: &dyn puffkin_inventory::Inventory) -> u8 {
    let size = inventory.size();
    if size == 0 {
        return 0;
    }
    let mut fill_sum = 0.0;
    let mut non_empty_count = 0;
    inventory.all_stacks(&mut |stack| {
        if !stack.is_empty() {
            let max_stack = stack.get_max_stack_size() as f32;
            let count = stack.item_count as f32;
            fill_sum += count / max_stack;
            non_empty_count += 1;
        }
        true
    });
    if non_empty_count == 0 {
        return 0;
    }
    let percentage = fill_sum / (size as f32);
    let output = 1.0 + percentage * 14.0;
    output.floor() as u8
}

pub fn push_entities_up(
    world: &World,
    old_state: &BlockState,
    new_state: &BlockState,
    pos: &BlockPos,
) {
    // Shapes.join(old, new, ONLY_SECOND). Block shapes are boxes, so an old box under a new
    // box's whole footprint only raises that box's floor.
    let origin = pos.0.to_f64();
    let added: Vec<BoundingBox> = new_state
        .get_block_collision_shapes()
        .filter_map(|mut shape| {
            for old in old_state.get_block_collision_shapes() {
                if old.min.x <= shape.min.x
                    && old.max.x >= shape.max.x
                    && old.min.z <= shape.min.z
                    && old.max.z >= shape.max.z
                    && old.min.y <= shape.min.y
                    && old.max.y > shape.min.y
                {
                    shape.min.y = old.max.y;
                }
            }
            (shape.max.y > shape.min.y).then(|| shape.shift(origin))
        })
        .collect();
    let Some(bounds) = added.iter().copied().reduce(|a, b| {
        BoundingBox::new(
            Vector3::new(
                a.min.x.min(b.min.x),
                a.min.y.min(b.min.y),
                a.min.z.min(b.min.z),
            ),
            Vector3::new(
                a.max.x.max(b.max.x),
                a.max.y.max(b.max.y),
                a.max.z.max(b.max.z),
            ),
        )
    }) else {
        return;
    };

    let entities = world.get_entities_at_box(&bounds).into_iter().chain(
        world
            .get_players_at_box(&bounds)
            .into_iter()
            .filter(|player| !player.is_spectator())
            .map(|player| player as Arc<dyn EntityBase>),
    );
    for entity in entities {
        let raised = entity
            .get_entity()
            .bounding_box
            .load()
            .shift(Vector3::new(0.0, 1.0, 0.0));
        let offset = added
            .iter()
            .filter(|shape| {
                shape.min.x < raised.max.x
                    && shape.max.x > raised.min.x
                    && shape.min.z < raised.max.z
                    && shape.max.z > raised.min.z
                    && shape.max.y <= raised.min.y
            })
            .map(|shape| shape.max.y - raised.min.y)
            .fold(-1.0f64, f64::max);
        entity.teleport_relative(Vector3::new(0.0, 1.0 + offset, 0.0));
    }
}

/// Vanilla `turnToBaseBlock` of `FarmlandBlock` and `PathBlock`: raises what stands on the
/// lower block before the full one replaces it.
pub fn turn_to_dirt(
    world: &Arc<World>,
    old_state: &BlockState,
    pos: &BlockPos,
    source_entity: Option<&dyn EntityBase>,
) {
    let dirt = Block::DIRT.default_state;
    push_entities_up(world, old_state, dirt, pos);
    world.set_block_state(pos, dirt.id, BlockFlags::NOTIFY_ALL);
    world.emit_game_event_with_context(
        GameEvent::BlockChange.name(),
        pos.to_centered_f64(),
        &GameEventContext::new(source_entity, Some(dirt)),
    );
}
