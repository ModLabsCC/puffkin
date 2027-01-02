use crate::block::{
    BlockBehaviour, BlockHitResult, BlockMetadata, BlockPlaceContext, BonemealArgs, BounceOnArgs,
    FluidMetadata, GetInsideCollisionShapeArgs, GetScreenHandlerFactoryArgs, OnEntityCollisionArgs,
    OnEntityStepArgs, OnLandedUponArgs, OnProjectileHitArgs, PathComputationType, block_item_stack,
};
use crate::entity::EntityBase;
use crate::entity::block_effects::InsideBlockEffects;
use crate::entity::player::Player;
use crate::server::Server;
use crate::world::{World, areas::rule};
use puffkin_data::BlockStateId;
use puffkin_data::block_rotation::{Mirror, Rotation};
use puffkin_data::data_component_impl::EquipmentSlot;
use puffkin_data::fluid::Fluid;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockId, BlockState};
use puffkin_inventory::screen_handler::ScreenHandlerFactory;
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::tick::TickSpeed;
use puffkin_world::world::{BlockAccessor, BlockFlags, ShapeUpdateLevel};
use rustc_hash::FxHashMap;
use std::cell::Cell;
use std::sync::Arc;

use super::BlockIsReplacing;
use super::fluid::{FluidBehaviour, update_fluid_shape};
pub use super::placement::BlockPlacingError;
use super::{
    AttackArgs, BrokenArgs, CanPlaceAtArgs, CanUpdateAtArgs, EmitsRedstonePowerArgs, ExplodeArgs,
    GetRedstonePowerArgs, GetStateForNeighborUpdateArgs, NormalUseArgs, OnPlaceArgs,
    OnStateReplacedArgs, OnSyncedBlockEventArgs, PlacedArgs, PlayerPlacedArgs, PrepareArgs,
    UseWithItemArgs,
};

// ActionResult.java
#[derive(PartialEq, Eq)]
pub enum BlockActionResult {
    /// Action was successful | Same as SUCCESS in vanilla
    Success,
    /// Action was successful and we should swing the hand for the server | Same as `SUCCESS_SERVER` in vanilla
    SuccessServer,
    /// Block other actions from being executed | Same as CONSUME in vanilla
    Consume,
    /// Allow other actions from being executed, but indicate it failed | Same as FAIL in vanilla
    Fail,
    /// Allow other actions from being executed | Same as PASS in vanilla
    Pass,
    /// Use default action for the block: `normal_use` | Same as `PASS_TO_DEFAULT_BLOCK_ACTION` in vanilla
    PassToDefaultBlockAction,
}

impl BlockActionResult {
    #[must_use]
    pub const fn consumes_action(&self) -> bool {
        matches!(self, Self::Consume | Self::Success | Self::SuccessServer)
    }

    /// Vanilla `InteractionResult.Success.shouldSwing`.
    #[must_use]
    pub const fn should_swing(&self) -> bool {
        matches!(self, Self::Success | Self::SuccessServer)
    }
}

/// Marks a block with no registered behaviour. Never handed out as a real index.
const NO_BEHAVIOUR: u16 = u16::MAX;

pub struct BlockRegistry {
    block_indices: [u16; puffkin_data::BlockId::COUNT as usize],
    behaviours: Vec<Arc<dyn BlockBehaviour>>,
    fluids: FxHashMap<u16, Arc<dyn FluidBehaviour>>,
    /// Type name of each entry in `behaviours`, so tests can check which family a block resolves to.
    behaviour_names: Vec<&'static str>,
}

impl Default for BlockRegistry {
    fn default() -> Self {
        Self {
            block_indices: [NO_BEHAVIOUR; puffkin_data::BlockId::COUNT as usize],
            behaviours: Vec::new(),
            fluids: FxHashMap::default(),
            behaviour_names: Vec::new(),
        }
    }
}

impl BlockRegistry {
    pub fn bone_meal(
        &self,
        block: &Block,
        world: &Arc<World>,
        position: &BlockPos,
        state_id: BlockStateId,
    ) -> bool {
        let Some(behaviour) = self.get_puffkin_block(block.id) else {
            return false;
        };
        let args = BonemealArgs {
            world,
            block,
            position,
            state_id,
        };
        if !behaviour.is_valid_bonemeal_target(args) {
            return false;
        }
        if behaviour.is_bonemeal_success(args) {
            if let Some(server) = world.server.upgrade() {
                let mut event =
                    crate::plugin::api::events::block::block_fertilize::BlockFertilizeEvent::new(
                        *position,
                        world.clone(),
                        None,
                        vec![],
                    );
                event = server.plugin_manager.fire_blocking(&server, event);
                if event.cancelled {
                    return false;
                }
            }
            behaviour.perform_bonemeal(args);
        }
        true
    }

    #[allow(clippy::expect_used)]
    pub fn register<T: BlockBehaviour + BlockMetadata + 'static>(&mut self, block: T) {
        self.register_inner(block, false);
    }

    /// Registers a block behaviour that intentionally replaces a broader tag-based registration
    /// (for example a specific flower or sapling registered after its tag family).
    #[allow(clippy::expect_used)]
    pub fn register_override<T: BlockBehaviour + BlockMetadata + 'static>(&mut self, block: T) {
        self.register_inner(block, true);
    }

    #[allow(clippy::expect_used)]
    fn register_inner<T: BlockBehaviour + BlockMetadata + 'static>(
        &mut self,
        block: T,
        allow_override: bool,
    ) {
        let ids = T::ids();
        let idx = u16::try_from(self.behaviours.len())
            .ok()
            .filter(|idx| *idx != NO_BEHAVIOUR)
            .expect("Too many block behaviours for the index table");
        self.behaviours.push(Arc::new(block));
        self.behaviour_names.push(std::any::type_name::<T>());
        debug_assert!(
            !allow_override
                || ids
                    .iter()
                    .any(|i| self.block_indices[i.as_u16() as usize] != NO_BEHAVIOUR),
            "`{}` overrides nothing; use `register`",
            std::any::type_name::<T>(),
        );
        for i in ids {
            let slot = &mut self.block_indices[i.as_u16() as usize];
            debug_assert!(
                allow_override || *slot == NO_BEHAVIOUR,
                "Duplicate block behaviour registration for block `{}` (type `{}`); use `register_override` if intentional",
                i.to_block().name,
                std::any::type_name::<T>(),
            );
            *slot = idx;
        }
    }

    pub fn register_fluid<T: FluidBehaviour + FluidMetadata + 'static>(&mut self, fluid: T) {
        let ids = T::ids();
        let val = Arc::new(fluid);
        self.fluids.reserve(ids.len());
        for i in ids {
            self.fluids.insert(i, val.clone());
        }
    }

    pub fn on_synced_block_event(
        &self,
        block: &Block,
        world: &Arc<World>,
        position: &BlockPos,
        r#type: u8,
        data: u8,
    ) -> bool {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.on_synced_block_event(OnSyncedBlockEventArgs {
                world,
                block,
                position,
                r#type,
                data,
            });
        }
        false
    }

    /// Returns whether the block has a reaction to entities inside it.
    #[expect(clippy::too_many_arguments)]
    pub fn on_entity_collision(
        &self,
        block: &Block,
        world: &Arc<World>,
        entity: &dyn EntityBase,
        position: &BlockPos,
        state: &BlockState,
        server: &Server,
        effects: &mut InsideBlockEffects,
        is_precise: bool,
    ) -> bool {
        self.get_puffkin_block(block.id)
            .is_some_and(|puffkin_block| {
                effects.collect(|effects| {
                    puffkin_block.on_entity_collision(OnEntityCollisionArgs {
                        server,
                        world,
                        block,
                        state,
                        position,
                        entity,
                        effects,
                        is_precise,
                    });
                })
            })
    }

    /// Returns whether the block has a reaction to entities on it.
    pub fn on_entity_step(
        &self,
        block: &Block,
        world: &Arc<World>,
        entity: &dyn EntityBase,
        position: &BlockPos,
        state: &BlockState,
    ) -> bool {
        self.get_puffkin_block(block.id)
            .is_some_and(|puffkin_block| {
                let ignored = Cell::new(false);
                puffkin_block.on_entity_step(OnEntityStepArgs {
                    world,
                    block,
                    state,
                    position,
                    entity,
                    ignored: &ignored,
                });
                !ignored.get()
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_projectile_hit(
        &self,
        block: &Block,
        world: &Arc<World>,
        projectile: &dyn EntityBase,
        position: &BlockPos,
        state: &BlockState,
        hit_pos: &Vector3<f64>,
        server: &Server,
    ) {
        if let Some(puffkin_block) = self.get_puffkin_block(block.id) {
            puffkin_block.on_projectile_hit(OnProjectileHitArgs {
                server,
                world,
                block,
                state,
                position,
                projectile,
                hit_pos,
            });
        }
    }

    pub fn on_entity_collision_fluid(
        &self,
        fluid: &'static Fluid,
        effects: &mut InsideBlockEffects,
    ) {
        let puffkin_fluid = self.get_puffkin_fluid(fluid.id);
        if let Some(puffkin_fluid) = puffkin_fluid {
            puffkin_fluid.on_entity_collision(effects);
        }
    }

    pub fn on_use(
        &self,
        block: &Block,
        player: &Arc<Player>,
        position: &BlockPos,
        hit: &BlockHitResult<'_>,
        server: &Server,
        world: &Arc<World>,
    ) -> BlockActionResult {
        if !world.areas_allow(rule::USE, position.to_centered_f64(), Some(player)) {
            return BlockActionResult::Pass;
        }
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.normal_use(NormalUseArgs {
                server,
                world,
                block,
                position,
                player,
                hit,
            });
        }
        BlockActionResult::Pass
    }

    #[must_use]
    pub fn get_clone_item_stack(&self, block: &Block, state_id: BlockStateId) -> Option<ItemStack> {
        self.get_puffkin_block(block.id).map_or_else(
            || block_item_stack(block),
            |puffkin_block| puffkin_block.get_clone_item_stack(block, state_id),
        )
    }

    pub fn get_screen_handler_factory(
        &self,
        block: &Block,
        player: &Arc<Player>,
        position: &BlockPos,
        server: &Server,
        world: &Arc<World>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.get_screen_handler_factory(GetScreenHandlerFactoryArgs {
                server,
                world,
                block,
                position,
                player,
            });
        }
        None
    }

    pub fn explode(
        &self,
        block: &Block,
        world: &Arc<World>,
        position: &BlockPos,
        explosion: &crate::world::Explosion<'_>,
    ) {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.explode(ExplodeArgs {
                world,
                block,
                position,
                explosion,
            });
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn use_with_item(
        &self,
        block: &Block,
        player: &Arc<Player>,
        position: &BlockPos,
        hit: &BlockHitResult<'_>,
        item_stack: &mut ItemStack,
        equipment_slot: &EquipmentSlot,
        server: &Server,
        world: &Arc<World>,
    ) -> BlockActionResult {
        if !world.areas_allow(rule::USE, position.to_centered_f64(), Some(player)) {
            // The client may already show an open door
            player.sync_block_state(world, *position);
            return BlockActionResult::Pass;
        }
        if let Some(result) = world.use_custom_container(position, player) {
            return result;
        }
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.use_with_item(UseWithItemArgs {
                server,
                world,
                block,
                position,
                player,
                hit,
                item_stack,
                equipment_slot,
            });
        }
        BlockActionResult::Pass
    }

    #[expect(clippy::too_many_arguments)]
    pub fn can_place_at(
        &self,
        server: Option<&Server>,
        world: Option<&World>,
        block_accessor: &dyn BlockAccessor,
        player: Option<&Player>,
        block: &Block,
        state: &BlockState,
        position: &BlockPos,
        direction: Option<BlockDirection>,
        place_context: Option<&BlockPlaceContext>,
    ) -> bool {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.can_place_at(CanPlaceAtArgs {
                server,
                world,
                block_accessor,
                block,
                state,
                position,
                direction,
                player,
                place_context,
            });
        }
        true
    }

    #[must_use]
    pub fn has_placement_collision(&self, block: &Block) -> bool {
        self.get_puffkin_block(block.id)
            .is_none_or(|puffkin_block| puffkin_block.has_placement_collision())
    }

    #[expect(clippy::too_many_arguments)]
    pub fn can_update_at(
        &self,
        world: &World,
        block: &Block,
        state_id: BlockStateId,
        position: &BlockPos,
        direction: BlockDirection,
        place_context: &BlockPlaceContext,
        player: &Player,
    ) -> bool {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.can_update_at(CanUpdateAtArgs {
                world,
                block,
                state_id,
                position,
                direction,
                player,
                place_context,
            });
        }
        false
    }

    #[expect(clippy::too_many_arguments)]
    pub fn on_place(
        &self,
        server: &Server,
        world: &World,
        player: &Player,
        block: &Block,
        position: &BlockPos,
        direction: BlockDirection,
        replacing: BlockIsReplacing,
        place_context: &BlockPlaceContext,
    ) -> BlockStateId {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return block.own_state(puffkin_block.on_place(OnPlaceArgs {
                server,
                world,
                block,
                position,
                direction,
                player,
                replacing,
                place_context,
            }));
        }
        block.default_state.id
    }

    pub fn player_placed(
        &self,
        world: &Arc<World>,
        block: &Block,
        state_id: BlockStateId,
        position: &BlockPos,
        direction: BlockDirection,
        player: &Player,
    ) {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.player_placed(PlayerPlacedArgs {
                world,
                block,
                state_id,
                position,
                direction,
                player,
            });
        }
    }

    pub fn on_placed(
        &self,
        world: &Arc<World>,
        block: &Block,
        state_id: BlockStateId,
        position: &BlockPos,
        old_state_id: BlockStateId,
        notify: bool,
    ) {
        if block != old_state_id.to_block() {
            let state = world.get_block_state(position);
            // Vanilla `MovingPistonBlock.newBlockEntity` is null: the piston adds the moving block.
            if state.has_block_entity()
                && block != &Block::MOVING_PISTON
                && world.get_block_entity(position).is_none()
                && let Some(entity) =
                    crate::block::entities::create_block_entity_for_state(state.id, *position)
            {
                world.add_block_entity(entity);
            }
        }

        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.on_state_placed(PlacedArgs {
                world,
                block,
                state_id,
                old_state_id,
                position,
                notify,
            });
        }
    }

    pub fn on_placed_fluid(&self, world: &Arc<World>, fluid: &'static Fluid, position: &BlockPos) {
        let puffkin_fluid = self.get_puffkin_fluid(fluid.id);
        if let Some(puffkin_fluid) = puffkin_fluid {
            puffkin_fluid.placed(world, fluid, position);
        }
    }

    pub fn on_landed_upon(
        &self,
        block: &Block,
        world: &Arc<World>,
        fall_distance: f64,
        entity: &dyn EntityBase,
    ) {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.on_landed_upon(OnLandedUponArgs {
                world,
                block,
                fall_distance,
                entity,
            });
        } else {
            let reduced_fall_distance =
                fall_distance * f64::from(1.0 - block.fall_distance_reduction);
            entity.cause_fall_damage(entity, reduced_fall_distance, 1.0);
        }
    }

    pub fn bounce_on(
        &self,
        world: &Arc<World>,
        block: &Block,
        state: &BlockState,
        position: &BlockPos,
        entity: &dyn EntityBase,
        fall_distance: f64,
    ) {
        if let Some(puffkin_block) = self.get_puffkin_block(block.id) {
            puffkin_block.bounce_on(BounceOnArgs {
                world,
                block,
                state,
                position,
                entity,
                fall_distance,
            });
        }
    }

    pub fn attack(
        &self,
        world: &Arc<World>,
        block: &Block,
        state: &BlockState,
        position: &BlockPos,
        player: &Arc<Player>,
    ) {
        if !world.areas_allow(rule::BREAK, position.to_centered_f64(), Some(player)) {
            return;
        }
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.attack(AttackArgs {
                world,
                block,
                state,
                position,
                player,
            });
        }
    }

    pub fn broken(
        &self,
        world: &Arc<World>,
        block: &Block,
        player: &Arc<Player>,
        position: &BlockPos,
        server: &Server,
        state: &BlockState,
    ) {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.broken(BrokenArgs {
                block,
                player,
                position,
                server,
                world,
                state,
            });
        }
    }

    pub fn on_state_replaced(
        &self,
        world: &Arc<World>,
        block: &Block,
        position: &BlockPos,
        old_state_id: BlockStateId,
        moved: bool,
        flags: BlockFlags,
    ) {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.on_state_replaced(OnStateReplacedArgs {
                world,
                block,
                old_state_id,
                position,
                moved,
                flags,
            });
        }
    }

    pub fn prepare(
        &self,
        world: &Arc<World>,
        position: &BlockPos,
        block: &Block,
        state_id: BlockStateId,
        flags: BlockFlags,
    ) {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            puffkin_block.prepare(PrepareArgs {
                world,
                block,
                state_id,
                position,
                flags,
            });
        }
    }

    #[expect(clippy::too_many_arguments)]
    pub fn get_state_for_neighbor_update(
        &self,
        level: &dyn ShapeUpdateLevel,
        world: Option<&Arc<World>>,
        block: &Block,
        state_id: BlockStateId,
        position: &BlockPos,
        direction: BlockDirection,
        neighbor_location: &BlockPos,
        neighbor_state_id: BlockStateId,
    ) -> BlockStateId {
        update_fluid_shape(level, world, position, state_id, neighbor_state_id);
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            let state =
                puffkin_block.get_state_for_neighbor_update(GetStateForNeighborUpdateArgs {
                    level,
                    world,
                    block,
                    state_id,
                    position,
                    direction,
                    neighbor_position: neighbor_location,
                    neighbor_state_id,
                });
            return block.own_state(state);
        }
        state_id
    }

    pub fn update_neighbors(&self, world: &Arc<World>, position: &BlockPos, flags: BlockFlags) {
        for direction in BlockDirection::abstract_block_update_order() {
            let pos = position.offset(direction.to_offset());

            world.replace_with_state_for_neighbor_update(&pos, direction.opposite(), flags);
        }
    }

    /// Vanilla `PistonStructureResolver.isSticky`.
    #[must_use]
    pub fn is_sticky(&self, block: &Block) -> bool {
        self.get_puffkin_block(block.id)
            .is_some_and(|behaviour| behaviour.is_sticky())
    }

    /// Vanilla `PistonStructureResolver.canStickToEachOther`.
    #[must_use]
    pub fn can_stick_to_each_other(&self, block: &Block, other: &Block) -> bool {
        let can_stick_to = |from: &Block, to: &Block| {
            self.get_puffkin_block(from.id)
                .is_none_or(|behaviour| behaviour.can_stick_to(to))
        };
        can_stick_to(block, other)
            && can_stick_to(other, block)
            && (self.is_sticky(block) || self.is_sticky(other))
    }

    #[must_use]
    pub fn launches_entities_when_moved(&self, block: &Block) -> bool {
        self.get_puffkin_block(block.id)
            .is_some_and(|behaviour| behaviour.launches_entities_when_moved())
    }

    #[must_use]
    pub fn is_sticky_for_entities(&self, block: &Block) -> bool {
        self.get_puffkin_block(block.id)
            .is_some_and(|behaviour| behaviour.is_sticky_for_entities())
    }

    #[inline]
    #[must_use]
    pub fn get_puffkin_block(&self, block: BlockId) -> Option<&Arc<dyn BlockBehaviour>> {
        let idx = self.block_indices[block.base().as_u16() as usize];
        if idx == NO_BEHAVIOUR {
            None
        } else {
            self.behaviours.get(idx as usize)
        }
    }

    /// By block ID.
    #[must_use]
    pub fn tick_speeds(&self) -> Box<[TickSpeed]> {
        self.block_indices
            .iter()
            .map(|&index| {
                self.behaviours
                    .get(usize::from(index))
                    .map_or(TickSpeed::Game, |behaviour| behaviour.tick_speed())
            })
            .collect()
    }

    /// The type name (`DoorBlock`) of the behaviour that handles a block.
    #[must_use]
    pub fn behaviour_name(&self, block: BlockId) -> Option<&'static str> {
        let idx = self.block_indices[block.base().as_u16() as usize];
        (idx != NO_BEHAVIOUR).then(|| {
            let name = self.behaviour_names[idx as usize];
            name.rsplit("::").next().unwrap_or(name)
        })
    }

    #[must_use]
    pub fn get_puffkin_fluid(&self, fluid_id: u16) -> Option<&Arc<dyn FluidBehaviour>> {
        self.fluids.get(&fluid_id)
    }

    #[must_use]
    pub fn emits_redstone_power(
        &self,
        block: &Block,
        state: &BlockState,
        direction: BlockDirection,
    ) -> bool {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.emits_redstone_power(EmitsRedstonePowerArgs {
                block,
                state,
                direction,
            });
        }
        false
    }

    #[must_use]
    pub fn is_signal_source(&self, block: &Block, state: &BlockState) -> bool {
        self.get_puffkin_block(block.id)
            .is_some_and(|puffkin_block| {
                BlockDirection::all().into_iter().any(|direction| {
                    puffkin_block.emits_redstone_power(EmitsRedstonePowerArgs {
                        block,
                        state,
                        direction,
                    })
                })
            })
    }

    pub fn get_weak_redstone_power(
        &self,
        block: &Block,
        world: &World,
        position: &BlockPos,
        state: &BlockState,
        direction: BlockDirection,
    ) -> u8 {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.get_weak_redstone_power(GetRedstonePowerArgs {
                world,
                block,
                state,
                position,
                direction,
            });
        }
        0
    }

    pub fn get_strong_redstone_power(
        &self,
        block: &Block,
        world: &World,
        position: &BlockPos,
        state: &BlockState,
        direction: BlockDirection,
    ) -> u8 {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.get_strong_redstone_power(GetRedstonePowerArgs {
                world,
                block,
                state,
                position,
                direction,
            });
        }
        0
    }

    pub fn get_inside_collision_shape(
        &self,
        block: &Block,
        world: &World,
        state: &BlockState,
        position: &BlockPos,
        entity: &dyn EntityBase,
    ) -> BoundingBox {
        let puffkin_block = self.get_puffkin_block(block.id);
        if let Some(puffkin_block) = puffkin_block {
            return puffkin_block.get_inside_collision_shape(GetInsideCollisionShapeArgs {
                world,
                block,
                state,
                position,
                entity,
            });
        }
        BoundingBox::full_block()
    }

    #[must_use]
    pub fn mirror(
        &self,
        block: &Block,
        state_id: BlockStateId,
        mirror: Mirror,
    ) -> &'static BlockState {
        self.get_puffkin_block(block.id).map_or_else(
            || block.mirror(state_id, mirror),
            |puffkin_block| puffkin_block.mirror(block, state_id, mirror),
        )
    }

    #[must_use]
    pub fn rotate(
        &self,
        block: &Block,
        state_id: BlockStateId,
        rotation: Rotation,
    ) -> &'static BlockState {
        self.get_puffkin_block(block.id).map_or_else(
            || block.rotate(state_id, rotation),
            |puffkin_block| puffkin_block.rotate(block, state_id, rotation),
        )
    }

    #[must_use]
    pub fn is_pathfindable(
        &self,
        block: &Block,
        state: &BlockState,
        computation_type: PathComputationType,
    ) -> bool {
        if block == &Block::WATER || block == &Block::LAVA {
            return puffkin_data::fluid::Fluid::of_block_state(state.id).is_pathfindable();
        }
        self.get_puffkin_block(block.id).map_or_else(
            || match computation_type {
                PathComputationType::Water => puffkin_data::fluid::Fluid::of_block_state(state.id)
                    .has_tag(&tag::Fluid::MINECRAFT_WATER),
                PathComputationType::Land | PathComputationType::Air => !state.is_full_cube(),
            },
            |puffkin_block| puffkin_block.is_pathfindable(state, computation_type),
        )
    }
}
