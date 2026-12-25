use puffkin_core::block::common::chests;
use puffkin_core::block::common::chests::ChestTypeExt;
use std::sync::Arc;

use crate::weathering_copper;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::chest::ChestBlockEntity;
use puffkin_core::block::entities::jukebox::JukeboxBlockEntity;
use puffkin_data::BlockStateId;
use puffkin_data::block_properties::{ChestLikeProperties, ChestType, HorizontalFacing};
use puffkin_data::block_transformer::{get_unwaxed, get_waxed};
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockId, translation};
use puffkin_inventory::Inventory;
use puffkin_inventory::generic_container_screen_handler::{
    create_generic_9x3, create_generic_9x6, create_jukebox,
};
use puffkin_inventory::player::player_inventory::PlayerInventory;
use puffkin_inventory::screen_handler::{
    InventoryPlayer, ScreenHandlerFactory, SharedScreenHandler,
};
use puffkin_inventory::window_property::PropertyDelegate;
use puffkin_macros::{puffkin_block, puffkin_block_from_tag};
use puffkin_util::GameMode;
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_world::world::BlockFlags;
use std::sync::Mutex;

use puffkin_core::block::entities::can_unlock;
use puffkin_core::block::{
    BlockBehaviour, BrokenArgs, EmitsRedstonePowerArgs, GetComparatorOutputArgs,
    GetRedstonePowerArgs, GetScreenHandlerFactoryArgs, GetStateForNeighborUpdateArgs,
    NormalUseArgs, OnPlaceArgs, OnSyncedBlockEventArgs, PathComputationType, PlacedArgs,
    RandomTickArgs, registry::BlockActionResult,
};
use puffkin_core::entity::EntityBase;
use puffkin_core::entity::player::Player;
use puffkin_core::world::World;
use puffkin_data::BlockState;

struct ChestScreenFactory {
    inventory: Arc<dyn Inventory>,
    loot_pending: bool,
    jukebox_data: Option<Arc<dyn PropertyDelegate>>,
}

impl ScreenHandlerFactory for ChestScreenFactory {
    fn create_screen_handler(
        &self,
        sync_id: u8,
        player_inventory: &Arc<PlayerInventory>,
        player: &dyn InventoryPlayer,
    ) -> Option<SharedScreenHandler> {
        if self.loot_pending && player.is_spectator() {
            return None;
        }

        let concrete_handler = if self.inventory.size() > 27 {
            create_generic_9x6(sync_id, player_inventory, self.inventory.clone(), player)
        } else if let Some(jukebox_data) = &self.jukebox_data {
            create_jukebox(
                sync_id,
                player_inventory,
                self.inventory.clone(),
                player,
                jukebox_data.clone(),
            )
        } else {
            create_generic_9x3(sync_id, player_inventory, self.inventory.clone(), player)
        };

        let concrete_arc = Arc::new(Mutex::new(concrete_handler));

        Some(concrete_arc as SharedScreenHandler)
    }

    fn get_display_name(&self) -> TextComponent {
        if self.inventory.size() > 27 {
            puffkin_macros::translate_cross!(
                translation::java::CONTAINER_CHESTDOUBLE,
                translation::bedrock::CONTAINER_CHESTDOUBLE
            )
        } else {
            puffkin_macros::translate_cross!(
                translation::java::CONTAINER_CHEST,
                translation::bedrock::CONTAINER_CHEST
            )
        }
    }
}

// Shared chest behavior implementations
const LID_ANIMATION_EVENT_TYPE: u8 = 1;

fn on_place_chest_impl(args: &OnPlaceArgs<'_>) -> BlockStateId {
    let mut chest_props = ChestLikeProperties::default(args.block);
    chest_props.waterlogged = args.replacing.water_source();

    let (r#type, facing) = compute_chest_props(
        args.world,
        args.player,
        args.block,
        args.position,
        args.direction,
    );
    chest_props.facing = facing;
    chest_props.r#type = r#type;

    chest_props.to_state_id(args.block)
}

fn placed_chest_impl(args: &PlacedArgs<'_>) {
    let chest_props = ChestLikeProperties::from_state_id(args.state_id);
    let connected_towards = match chest_props.r#type {
        ChestType::Single => return,
        ChestType::Left => chest_props.facing.rotate_clockwise(),
        ChestType::Right => chest_props.facing.rotate_counter_clockwise(),
    };

    let block = Block::from_state_id(args.state_id);
    if let Some(mut neighbor_props) = chests::get_chest_properties_if_can_connect(
        args.world,
        block,
        args.position,
        chest_props.facing,
        connected_towards,
        ChestType::Single,
    ) {
        neighbor_props.r#type = chest_props.r#type.opposite();

        args.world.set_block_state(
            &args.position.offset(connected_towards.to_offset()),
            neighbor_props.to_state_id(block),
            BlockFlags::NOTIFY_LISTENERS,
        );
    }
}

/// Computes the comparator output for a chest, combining both halves for double chests.
fn get_chest_comparator_output(args: &GetComparatorOutputArgs<'_>) -> Option<u8> {
    let state = args.world.get_block_state_id(args.position);
    let first_chest = args.world.get_block_entity(args.position)?;

    let chest_props = ChestLikeProperties::from_state_id(state);
    let other_pos = chests::connected_half(args.world, args.block, args.position, chest_props);

    // Vanilla passes `ignoreBeingBlocked = false`, so a blocked half reads zero.
    if chests::is_chest_blocked(args.world, args.position)
        || other_pos.is_some_and(|other_pos| chests::is_chest_blocked(args.world, &other_pos))
    {
        return Some(0);
    }

    // Vanilla reads every slot through `getItem`, which unpacks pending loot first.
    let second_chest = other_pos.and_then(|other_pos| args.world.get_block_entity(&other_pos));
    for entity in std::iter::once(&first_chest).chain(&second_chest) {
        chests::unpack_loot_table(args.world, entity.as_ref(), None);
    }

    let first_inventory = first_chest.get_inventory()?;
    let inventory = match second_chest.and_then(BlockEntity::get_inventory) {
        Some(second_inventory) => {
            chests::combine_halves(chest_props.r#type, first_inventory, second_inventory)
        }
        None => first_inventory,
    };
    Some(puffkin_core::block::calculate_comparator_output(
        inventory.as_ref(),
    ))
}

/// Returns a screen handler factory for opening a chest or double chest inventory.
///
/// Unpacks deferred loot tables on first open (for non-spectator players) and combines
/// connected inventories for double chests if neither chest half is obstructed.
fn get_chest_screen_handler_factory(
    args: GetScreenHandlerFactoryArgs<'_>,
) -> Option<Box<dyn ScreenHandlerFactory>> {
    let state = args.world.get_block_state_id(args.position);
    let first_chest = args.world.get_block_entity(args.position);

    let chest_props = ChestLikeProperties::from_state_id(state);
    let other_pos = chests::connected_half(args.world, args.block, args.position, chest_props);

    // Vanilla gives a blocked chest no menu, so it stays packed too.
    if chests::is_chest_blocked(args.world, args.position)
        || other_pos.is_some_and(|other_pos| chests::is_chest_blocked(args.world, &other_pos))
    {
        return None;
    }

    let second = other_pos.and_then(|other_pos| args.world.get_block_entity(&other_pos));
    // Both halves of a double chest are unpacked at once, like vanilla's CompoundContainer.
    let unlocked = first_chest
        .iter()
        .chain(&second)
        .filter_map(|entity| entity.get_lock())
        .all(|lock| can_unlock(&lock, args.player.inventory.held_item()));
    if args.player.gamemode.load() != GameMode::Spectator && unlocked {
        for entity in first_chest.iter().chain(&second) {
            chests::unpack_loot_table(args.world, entity.as_ref(), Some(args.player));
        }
    }

    let loot_pending = first_chest
        .iter()
        .chain(&second)
        .any(|entity| entity.has_loot_table());
    let first_inventory = first_chest.and_then(BlockEntity::get_inventory)?;

    let inventory = match second.and_then(BlockEntity::get_inventory) {
        Some(second_inventory) => {
            chests::combine_halves(chest_props.r#type, first_inventory, second_inventory)
        }
        None => first_inventory,
    };

    let jukebox_data = other_pos
        .is_none()
        .then(|| JukeboxBlockEntity::menu_data_below(args.world, args.position))
        .flatten();

    Some(Box::new(ChestScreenFactory {
        inventory,
        loot_pending,
        jukebox_data,
    }))
}

fn normal_use_chest_impl(args: &NormalUseArgs<'_>) -> BlockActionResult {
    // Vanilla awards the stat only when there is a menu, so a blocked chest doesn't count.
    if let Some(factory) = get_chest_screen_handler_factory(GetScreenHandlerFactoryArgs {
        server: args.server,
        world: args.world,
        block: args.block,
        position: args.position,
        player: args.player,
    }) && args
        .player
        .open_handled_screen(factory.as_ref(), Some(*args.position))
        .is_some()
    {
        let stat = if args.block.id == Block::TRAPPED_CHEST.id {
            puffkin_data::statistic::CustomStatistic::TriggerTrappedChest
        } else {
            puffkin_data::statistic::CustomStatistic::OpenChest
        };
        args.player.increment_stat(
            puffkin_data::statistic::StatisticCategory::Custom,
            stat as i32,
            1,
        );
        puffkin_core::entity::mob::piglin_ai::PiglinAi::anger_nearby_piglins(
            args.world,
            args.player,
            true,
        );
    }

    BlockActionResult::Success
}

fn broken_chest_impl(args: &BrokenArgs<'_>) {
    let chest_props = ChestLikeProperties::from_state_id(args.state.id);
    let connected_towards = match chest_props.r#type {
        ChestType::Single => return,
        ChestType::Left => chest_props.facing.rotate_clockwise(),
        ChestType::Right => chest_props.facing.rotate_counter_clockwise(),
    };

    if let Some(mut neighbor_props) = chests::get_chest_properties_if_can_connect(
        args.world,
        args.block,
        args.position,
        chest_props.facing,
        connected_towards,
        chest_props.r#type.opposite(),
    ) {
        neighbor_props.r#type = ChestType::Single;

        let neighbor_pos = args.position.offset(connected_towards.to_offset());
        args.world.set_block_state(
            &neighbor_pos,
            neighbor_props.to_state_id(args.world.get_block(&neighbor_pos)),
            BlockFlags::NOTIFY_LISTENERS,
        );
    }
}

#[puffkin_block_from_tag("c:chests/wooden")]
pub struct ChestBlock;

impl BlockBehaviour for ChestBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        on_place_chest_impl(&args)
    }

    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        args.r#type == LID_ANIMATION_EVENT_TYPE
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        placed_chest_impl(&args);
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        normal_use_chest_impl(&args)
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        get_chest_screen_handler_factory(args)
    }

    fn broken(&self, args: BrokenArgs<'_>) {
        broken_chest_impl(&args);
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        get_chest_comparator_output(&args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

/// Copper chests have the same behavior as wooden chests but also oxidize over time.
#[puffkin_block_from_tag("minecraft:copper_chests")]
pub struct CopperChestBlock;

impl CopperChestBlock {
    /// A copper chest placed next to another one takes the less oxidized block of the two.
    pub(crate) fn least_oxidized_of_connected(
        world: &World,
        position: &BlockPos,
        state_id: BlockStateId,
    ) -> BlockStateId {
        let block = Block::from_state_id(state_id);
        let props = ChestLikeProperties::from_state_id(state_id);
        let Some(direction) = chests::connected_direction(props) else {
            return state_id;
        };
        let connected = world.get_block(&position.offset(direction.to_offset()));
        if !block.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS)
            || !connected.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS)
        {
            return state_id;
        }
        let unwaxed = |block: &'static Block| get_unwaxed(block.id).map(BlockId::to_block);
        let (mut own, mut other) = (block, connected);
        if unwaxed(block).is_some() != unwaxed(connected).is_some() {
            own = unwaxed(block).unwrap_or(block);
            other = unwaxed(connected).unwrap_or(connected);
        }
        let age = |block: &'static Block| {
            crate::weathering_copper::get_weather_state(unwaxed(block).unwrap_or(block))
        };
        let least_oxidized = if age(block) <= age(connected) {
            own
        } else {
            other
        };
        props.to_state_id(least_oxidized)
    }

    /// The copper chest with the same age and wax as `copper_block`.
    pub(crate) fn chest_block_for_copper(copper_block: &Block) -> &'static Block {
        let unwaxed = get_unwaxed(copper_block.id).map(BlockId::to_block);
        let age = weathering_copper::get_weather_state(unwaxed.unwrap_or(copper_block))
            .map_or(0, |state| state.ordinal());
        let mut chest = &Block::COPPER_CHEST;
        for _ in 0..age {
            chest = weathering_copper::get_next(chest).unwrap_or(chest);
        }
        if unwaxed.is_some() {
            chest = get_waxed(chest.id).map_or(chest, BlockId::to_block);
        }
        chest
    }

    pub(crate) fn place_from_copper_block(
        world: &Arc<World>,
        pos: &BlockPos,
        copper_block: &Block,
        facing: HorizontalFacing,
    ) {
        let chest_block = Self::chest_block_for_copper(copper_block);
        let chest_type = if chests::get_chest_properties_if_can_connect(
            world,
            chest_block,
            pos,
            facing,
            facing.rotate_clockwise(),
            ChestType::Single,
        )
        .is_some()
        {
            ChestType::Left
        } else if chests::get_chest_properties_if_can_connect(
            world,
            chest_block,
            pos,
            facing,
            facing.rotate_counter_clockwise(),
            ChestType::Single,
        )
        .is_some()
        {
            ChestType::Right
        } else {
            ChestType::Single
        };

        let mut props = ChestLikeProperties::default(chest_block);
        props.facing = facing;
        props.r#type = chest_type;
        let state_id =
            Self::least_oxidized_of_connected(world, pos, props.to_state_id(chest_block));
        let chest_block = Block::from_state_id(state_id);

        world.set_block_state(pos, state_id, BlockFlags::NOTIFY_LISTENERS);
        if world.get_block_entity(pos).is_none() {
            world.add_block_entity(Arc::new(ChestBlockEntity::new(*pos)));
        }

        if let Some(connected_towards) = chests::connected_direction(props)
            && let Some(mut neighbor_props) = chests::get_chest_properties_if_can_connect(
                world,
                chest_block,
                pos,
                facing,
                connected_towards,
                ChestType::Single,
            )
        {
            neighbor_props.r#type = chest_type.opposite();
            world.set_block_state(
                &pos.offset(connected_towards.to_offset()),
                neighbor_props.to_state_id(chest_block),
                BlockFlags::NOTIFY_LISTENERS,
            );
        }
    }
}

impl
    crate::weathering_copper::ChangeOverTimeBlock<
        puffkin_core::block::common::weathering_copper::WeatherState,
    > for CopperChestBlock
{
    fn get_age(
        &self,
        block: &Block,
    ) -> Option<puffkin_core::block::common::weathering_copper::WeatherState> {
        crate::weathering_copper::get_weather_state(block)
    }

    fn get_chance_modifier(
        &self,
        age: puffkin_core::block::common::weathering_copper::WeatherState,
    ) -> f32 {
        crate::weathering_copper::get_chance_modifier(age)
    }

    fn get_next(&self, block: &Block) -> Option<&'static Block> {
        crate::weathering_copper::get_next(block)
    }

    fn get_previous(&self, block: &Block) -> Option<&'static Block> {
        crate::weathering_copper::get_previous(block)
    }

    fn get_first(&self, block: &Block) -> Option<&'static Block> {
        crate::weathering_copper::get_first(block)
    }
}

impl crate::weathering_copper::WeatheringCopper for CopperChestBlock {}

impl BlockBehaviour for CopperChestBlock {
    fn should_changed_state_keep_block_entity(&self, old_block: &Block) -> bool {
        old_block.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS)
    }

    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        Self::least_oxidized_of_connected(args.world, args.position, on_place_chest_impl(&args))
    }

    /// The two halves of a copper chest always share one block.
    fn get_state_for_neighbor_update(
        &self,
        args: GetStateForNeighborUpdateArgs<'_>,
    ) -> BlockStateId {
        let props = ChestLikeProperties::from_state_id(args.state_id);
        let neighbor = Block::from_state_id(args.neighbor_state_id);
        if let Some(direction) = chests::connected_direction(props)
            && args.position.offset(direction.to_offset()) == *args.neighbor_position
            && neighbor.has_tag(&tag::Block::MINECRAFT_COPPER_CHESTS)
            && {
                let neighbor_props = ChestLikeProperties::from_state_id(args.neighbor_state_id);
                neighbor_props.facing == props.facing
                    && neighbor_props.r#type == props.r#type.opposite()
            }
        {
            return props.to_state_id(neighbor);
        }
        args.state_id
    }

    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        args.r#type == LID_ANIMATION_EVENT_TYPE
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        placed_chest_impl(&args);
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        normal_use_chest_impl(&args)
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        get_chest_screen_handler_factory(args)
    }

    fn broken(&self, args: BrokenArgs<'_>) {
        broken_chest_impl(&args);
    }

    fn random_tick(&self, args: RandomTickArgs<'_>) {
        let current_state_id = args.world.get_block_state_id(args.position);
        let chest_props = ChestLikeProperties::from_state_id(current_state_id);

        // Only oxidize LEFT or SINGLE chests (not RIGHT) to prevent double oxidation
        if chest_props.r#type == ChestType::Right {
            return;
        }

        // Only oxidize if no players are viewing the chest
        let is_closed = args
            .world
            .get_block_entity(args.position)
            .is_some_and(|block_entity| {
                block_entity
                    .as_any()
                    .downcast_ref::<ChestBlockEntity>()
                    .is_some_and(|chest| chest.get_viewer_count() == 0)
            });
        if !is_closed {
            return;
        }

        crate::weathering_copper::change_over_time(args.world, args.position, args.block);
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        get_chest_comparator_output(&args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

/// Trapped chests have the same behavior as wooden chests but also emit redstone power based on viewer count.
#[puffkin_block("minecraft:trapped_chest")]
pub struct TrappedChestBlock;

impl BlockBehaviour for TrappedChestBlock {
    fn on_place(&self, args: OnPlaceArgs<'_>) -> BlockStateId {
        on_place_chest_impl(&args)
    }

    fn on_synced_block_event(&self, args: OnSyncedBlockEventArgs<'_>) -> bool {
        args.r#type == LID_ANIMATION_EVENT_TYPE
    }

    fn placed(&self, args: PlacedArgs<'_>) {
        placed_chest_impl(&args);
    }

    fn normal_use(&self, args: NormalUseArgs<'_>) -> BlockActionResult {
        normal_use_chest_impl(&args)
    }

    fn get_screen_handler_factory(
        &self,
        args: GetScreenHandlerFactoryArgs<'_>,
    ) -> Option<Box<dyn ScreenHandlerFactory>> {
        get_chest_screen_handler_factory(args)
    }

    fn broken(&self, args: BrokenArgs<'_>) {
        broken_chest_impl(&args);
    }

    fn emits_redstone_power(&self, _args: EmitsRedstonePowerArgs<'_>) -> bool {
        true
    }

    fn get_weak_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        use puffkin_core::block::entities::trapped_chest::TrappedChestBlockEntity;

        // Get viewer count from this chest
        let viewer_count = if let Some(block_entity) = args.world.get_block_entity(args.position)
            && let Some(trapped_chest) = block_entity
                .as_any()
                .downcast_ref::<TrappedChestBlockEntity>()
        {
            trapped_chest.get_viewer_count()
        } else {
            0
        };

        viewer_count.min(15) as u8
    }

    fn get_strong_redstone_power(&self, args: GetRedstonePowerArgs<'_>) -> u8 {
        // Strong power emitted to the block beneath the trapped chest
        // The block below queries with direction Up (from below looking up at the chest)
        if args.direction == BlockDirection::Up {
            self.get_weak_redstone_power(args)
        } else {
            0
        }
    }

    fn get_comparator_output(&self, args: GetComparatorOutputArgs<'_>) -> Option<u8> {
        get_chest_comparator_output(&args)
    }

    fn is_pathfindable(&self, _state: &BlockState, _computation_type: PathComputationType) -> bool {
        false
    }
}

fn compute_chest_props(
    world: &World,
    player: &Player,
    block: &Block,
    block_pos: &BlockPos,
    face: BlockDirection,
) -> (ChestType, HorizontalFacing) {
    let player_facing = player.get_entity().get_horizontal_facing();
    let chest_facing = player_facing.opposite();

    if player.get_entity().is_sneaking() {
        let Some(face) = face.to_horizontal_facing() else {
            return (ChestType::Single, chest_facing);
        };

        let (clicked_block, clicked_block_state) =
            world.get_block_and_state_id(&block_pos.offset(face.to_offset()));

        if chests::chest_can_connect_to(block, clicked_block) {
            let clicked_props = ChestLikeProperties::from_state_id(clicked_block_state);

            if clicked_props.r#type != ChestType::Single {
                return (ChestType::Single, chest_facing);
            }

            if clicked_props.facing.rotate_clockwise() == face {
                return (ChestType::Left, clicked_props.facing);
            } else if clicked_props.facing.rotate_counter_clockwise() == face {
                return (ChestType::Right, clicked_props.facing);
            }
        }

        return (ChestType::Single, chest_facing);
    }

    if chests::get_chest_properties_if_can_connect(
        world,
        block,
        block_pos,
        chest_facing,
        chest_facing.rotate_clockwise(),
        ChestType::Single,
    )
    .is_some()
    {
        (ChestType::Left, chest_facing)
    } else if chests::get_chest_properties_if_can_connect(
        world,
        block,
        block_pos,
        chest_facing,
        chest_facing.rotate_counter_clockwise(),
        ChestType::Single,
    )
    .is_some()
    {
        (ChestType::Right, chest_facing)
    } else {
        (ChestType::Single, chest_facing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;
    use puffkin_data::{dimension::Dimension, entity::EntityPose};
    use puffkin_world::chunk::ChunkData;

    #[tokio::test]
    async fn shift_extends_a_chest_while_flying() -> Result<(), Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let server = test_support::server(&folder).await?;
        let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
        let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Builder")?;
        let chest = BlockPos::new(8, 64, 8);
        world
            .level
            .loaded_chunks
            .insert(chest.chunk_position(), ChunkData::empty_sync(0, 0));
        let mut props = ChestLikeProperties::default(&Block::CHEST);
        props.facing = HorizontalFacing::North;
        world.set_block_state(
            &chest,
            props.to_state_id(&Block::CHEST),
            BlockFlags::NOTIFY_ALL,
        );
        // Looking west, onto the east side of the chest.
        player.get_entity().set_rotation(90.0, 60.0);
        let place = || {
            compute_chest_props(
                &world,
                &player,
                &Block::CHEST,
                &chest.add(1, 0, 0),
                BlockDirection::West,
            )
        };
        assert_eq!(place(), (ChestType::Single, HorizontalFacing::East));

        // A flying player keeps the standing pose.
        player.get_entity().set_sneaking(true);
        assert_eq!(player.get_entity().pose.load(), EntityPose::Standing);
        assert_eq!(place(), (ChestType::Right, HorizontalFacing::North));
        Ok(())
    }
}
