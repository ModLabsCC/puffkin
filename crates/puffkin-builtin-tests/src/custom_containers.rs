use std::sync::Arc;

use puffkin_core::custom_container::{
    ContainerKind, ContainerRecipe, CustomContainer, RecipePart, SlotKind, SlotRole,
};
use puffkin_core::entity::player::Player;
use puffkin_core::server::Server;
use puffkin_core::server::server_test_manager::server_world;
use puffkin_core::world::World;
use puffkin_data::block_properties::{
    ComparatorLikeProperties, Facing, FacingHopper, HopperLikeProperties, HorizontalFacing,
    RedstoneWireLikeProperties, StickyPistonLikeProperties,
};
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::screen::WindowType;
use puffkin_data::{Block, BlockDirection, BlockStateId};
use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult};
use puffkin_inventory::Inventory;
use puffkin_inventory::slot_rules::Faces;
use puffkin_protocol::codec::item_stack_seralizer::OptionalItemStackHash;
use puffkin_protocol::codec::recipe::{OwnedRecipeIngredient, StackIngredient};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::server::play::{SClickSlot, SlotActionType};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_util::text::TextComponent;
use puffkin_util::{GameMode, Hand};

use super::redstone_computers::rotated;

/// The kinds of these tests belong to a plugin that does not exist.
const PLUGIN: &str = "gametest";

const COPPER: usize = 0;
const IRON: usize = 1;
const BRONZE: usize = 2;
const SLAG: usize = 3;
const FUEL: usize = 4;
/// The slots of a player follow the ones of the crucible.
const SLOTS: i16 = 5;
const FIRST_HOTBAR_SLOT: i16 = SLOTS + 27;

const TOP: Faces = Faces::NONE.with(BlockDirection::Up);
const BOTTOM: Faces = Faces::NONE.with(BlockDirection::Down);
const SIDES: Faces = Faces::NONE
    .with(BlockDirection::North)
    .with(BlockDirection::East)
    .with(BlockDirection::South)
    .with(BlockDirection::West);

fn failed(message: impl std::fmt::Display) -> GameTestError {
    GameTestError::World(message.to_string())
}

fn slot(role: SlotRole, items: &[&str], insert: Faces, extract: Faces) -> SlotKind {
    SlotKind {
        role,
        accepts: (!items.is_empty()).then(|| items.iter().map(ToString::to_string).collect()),
        max_count: 16,
        insert,
        extract,
    }
}

const fn part<T>(item: T, slot: Option<usize>) -> RecipePart<T> {
    RecipePart { item, slot }
}

/// Melts three copper and an iron ingot into four gold ingots, and leaves gravel behind.
fn crucible(name: &str) -> Result<ContainerKind, String> {
    let mut kind = ContainerKind::new(
        name.to_owned(),
        TextComponent::text("Crucible"),
        WindowType::BrewingStand,
        vec![
            (
                COPPER,
                slot(
                    SlotRole::Input,
                    &["minecraft:copper_ingot"],
                    TOP,
                    Faces::NONE,
                ),
            ),
            (
                IRON,
                slot(SlotRole::Input, &["minecraft:iron_ingot"], TOP, Faces::NONE),
            ),
            (BRONZE, slot(SlotRole::Output, &[], Faces::NONE, BOTTOM)),
            (SLAG, slot(SlotRole::Output, &[], Faces::NONE, BOTTOM)),
            (
                FUEL,
                slot(SlotRole::Fuel, &["#minecraft:coals"], SIDES, Faces::NONE),
            ),
        ],
    )?;
    let copper = OwnedRecipeIngredient::Stack(Box::new(StackIngredient {
        items: OwnedRecipeIngredient::Simple("minecraft:copper_ingot".to_owned()),
        count: 3,
        components: None,
    }));
    kind.add_recipe(ContainerRecipe {
        id: "bronze".to_owned(),
        inputs: vec![
            part(copper, None),
            part(
                OwnedRecipeIngredient::Simple("minecraft:iron_ingot".to_owned()),
                None,
            ),
        ],
        outputs: vec![
            part(ItemStack::new(4, &Item::GOLD_INGOT), Some(BRONZE)),
            part(ItemStack::new(1, &Item::GRAVEL), Some(SLAG)),
        ],
        time: 10,
    })?;
    Ok(kind)
}

/// A crucible on a cauldron, and everything the tests need around it.
#[derive(Clone)]
struct Crucible {
    world: Arc<World>,
    server: Arc<Server>,
    position: BlockPos,
    container: Arc<CustomContainer>,
}

/// Every run has a kind of its own, because many can run at the same time.
fn register(test: &GameTestContext) -> GameTestResult<(Arc<World>, Arc<Server>, String)> {
    let Vector3 { x, y, z } = test.absolute_pos(&BlockPos::ZERO).0;
    let name = format!("gametest:crucible/{x}_{y}_{z}").replace('-', "m");
    let world = server_world(test)?;
    let server = world.server.upgrade();
    let server = server.ok_or_else(|| failed("Server stopped"))?;
    let kind = crucible(&name).map_err(failed)?;
    let kinds = &server.container_kinds;
    kinds.register(PLUGIN, kind).map_err(failed)?;
    Ok((world, server, name))
}

impl Crucible {
    async fn place(test: &GameTestContext, position: BlockPos) -> GameTestResult<Self> {
        let (world, server, name) = register(test)?;
        test.set_block_default(&position, &Block::CAULDRON).await?;
        let container = world
            .place_container(test.absolute_pos(&position), &name)
            .map_err(failed)?;
        Ok(Self {
            world,
            server,
            position,
            container,
        })
    }

    fn count(&self, slot: usize) -> u8 {
        self.container.get_stack(slot).item_count
    }

    /// Opens the crucible the way a click on the block does.
    async fn open(&self, test: &GameTestContext, name: &str) -> GameTestResult<Arc<Player>> {
        let player = test
            .spawn_simulated_player(name, Vector3::new(1.5, 1.0, 1.5), GameMode::Survival)
            .await?;
        player.use_block(&test.absolute_pos(&self.position), Hand::Right)?;
        self.world
            .get_player_by_id(player.entity_id())
            .ok_or_else(|| failed("The simulated player is missing"))
    }

    fn click(&self, player: &Arc<Player>, slot: i16, mode: SlotActionType) {
        let sync_id = {
            let screen = player.current_screen_handler.lock();
            let screen = screen
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let screen = screen.lock();
            screen
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .sync_id()
        };
        let click = SClickSlot {
            sync_id: VarInt(sync_id.into()),
            revision: VarInt(0),
            slot,
            button: SClickSlot::BUTTON_LEFT,
            mode,
            length_of_array: VarInt(0),
            array_of_changed_slots: Vec::new(),
            carried_item: OptionalItemStackHash(None),
        };
        player.on_slot_click(click, &self.server);
    }
}

fn hopper(facing: FacingHopper) -> BlockStateId {
    let mut properties = HopperLikeProperties::default(&Block::HOPPER);
    properties.facing = facing;
    properties.to_state_id(&Block::HOPPER)
}

/// Hoppers on every side bring the right things to the right slots, the crucible melts them, and
/// a hopper below takes both results.
pub async fn test_custom_container_works_with_hoppers(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let middle = BlockPos::new(2, 2, 2);
    let crucible = Crucible::place(&test, middle).await?;
    let (above, below) = (middle.up(), middle.down());
    let beside = [
        (BlockPos::new(1, 2, 2), FacingHopper::East),
        (BlockPos::new(3, 2, 2), FacingHopper::West),
        (BlockPos::new(2, 2, 1), FacingHopper::South),
        (BlockPos::new(2, 2, 3), FacingHopper::North),
    ];
    for (position, facing) in [(above, FacingHopper::Down), (below, FacingHopper::Down)]
        .into_iter()
        .chain(beside)
    {
        let state = rotated(&test, hopper(facing)).await?;
        test.set_block(&position, state).await?;
    }
    for (slot, item, count) in [
        (0, "minecraft:coal", 1),
        (1, "minecraft:iron_ingot", 1),
        (2, "minecraft:copper_ingot", 4),
    ] {
        test.set_container_item(&above, slot, item, count).await?;
    }
    for (position, _) in beside {
        test.set_container_item(&position, 0, "minecraft:copper_ingot", 1)
            .await?;
        test.set_container_item(&position, 1, "minecraft:charcoal", 1)
            .await?;
    }

    test.start_sequence()
        .then_idle(110)
        .then_execute(move |test| {
            let crucible = crucible.clone();
            async move {
                test.assert_container_contains_count(&below, "minecraft:gold_ingot", 4)
                    .await?;
                test.assert_container_contains_count(&below, "minecraft:gravel", 1)
                    .await?;
                test.assert_container_contains_count(&above, "minecraft:coal", 1)
                    .await?;
                for (position, _) in beside {
                    test.assert_container_contains_count(&position, "minecraft:copper_ingot", 1)
                        .await?;
                    test.assert_container_contains_count(&position, "minecraft:charcoal", 0)
                        .await?;
                }
                // Four pieces of charcoal came, and one burns.
                let left = [COPPER, IRON, BRONZE, SLAG, FUEL].map(|slot| crucible.count(slot));
                test.assert_true(
                    left == [1, 0, 0, 0, 3],
                    format!("The crucible has {left:?}"),
                )
            }
        })
        .then_succeed();
    Ok(())
}

/// Two players and the recipe work on the same slots, and nothing is lost or doubled.
pub async fn test_custom_container_is_shared_by_players(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let middle = BlockPos::new(2, 1, 2);
    let crucible = Crucible::place(&test, middle).await?;
    let first = crucible.open(&test, "FirstSmelter").await?;
    let second = crucible.open(&test, "SecondSmelter").await?;
    let players = [&first, &second].map(|player| player.entity_id());
    test.assert_true(
        crucible.container.viewers().len() == 2,
        "Not both players look into the crucible",
    )?;

    for (slot, item, count) in [
        (0, &Item::COPPER_INGOT, 40),
        (1, &Item::IRON_INGOT, 1),
        (2, &Item::COAL, 1),
        (3, &Item::DIRT, 1),
    ] {
        first.inventory.set_stack(slot, ItemStack::new(count, item));
    }
    // A slot takes as much as its kind says, and dirt fits nowhere.
    for slot in 0..4 {
        crucible.click(&first, FIRST_HOTBAR_SLOT + slot, SlotActionType::QuickMove);
    }
    let content = [COPPER, IRON, BRONZE, SLAG, FUEL].map(|slot| crucible.count(slot));
    test.assert_true(
        content == [16, 1, 0, 0, 1] && first.inventory.count_item(&Item::DIRT) == 1,
        format!("After the first player the crucible has {content:?}"),
    )?;

    // Both want the same copper. The second one is faster.
    let in_hand = |player: &Arc<Player>| cursor(player).item_count;
    crucible.click(&second, COPPER as i16, SlotActionType::Pickup);
    crucible.click(&first, COPPER as i16, SlotActionType::Pickup);
    test.assert_true(
        (in_hand(&second), in_hand(&first), crucible.count(COPPER)) == (16, 0, 0),
        "Both players took the same copper",
    )?;
    crucible.click(&second, BRONZE as i16, SlotActionType::Pickup);
    test.assert_true(
        in_hand(&second) == 16 && crucible.count(BRONZE) == 0,
        "The player could put something into an output",
    )?;
    crucible.click(&second, COPPER as i16, SlotActionType::Pickup);

    test.start_sequence()
        .then_idle(15)
        .then_execute(move |test| {
            let crucible = crucible.clone();
            let second = second.clone();
            async move {
                let content = [COPPER, IRON, BRONZE, SLAG, FUEL].map(|slot| crucible.count(slot));
                test.assert_true(
                    content == [13, 0, 4, 1, 0],
                    format!("The crucible made {content:?}"),
                )?;
                crucible.click(&second, BRONZE as i16, SlotActionType::QuickMove);
                test.assert_true(
                    second.inventory.count_item(&Item::GOLD_INGOT) == 4
                        && crucible.count(BRONZE) == 0,
                    "The second player did not get what the crucible made",
                )?;
                // The rest falls out, and nobody looks into nothing.
                test.set_air(&middle).await?;
                test.assert_item_entity_count("minecraft:copper_ingot", &middle, 2.0, 13)
                    .await?;
                test.assert_item_entity_count("minecraft:gravel", &middle, 2.0, 1)
                    .await?;
                test.assert_true(
                    crucible.container.is_removed(),
                    "The container is still there",
                )?;
                Ok(())
            }
        })
        .then_idle(3)
        .then_execute(move |test| async move { assert_screens_closed(&test, &players) })
        .then_succeed();
    Ok(())
}

fn assert_screens_closed(test: &GameTestContext, players: &[i32]) -> GameTestResult<()> {
    let world = server_world(test)?;
    for id in players {
        let player = world.get_player_by_id(*id);
        let player = player.ok_or_else(|| failed("A player is missing"))?;
        test.assert_false(
            player.has_open_container(),
            "A player still looks into a container that is gone",
        )?;
    }
    Ok(())
}

fn cursor(player: &Arc<Player>) -> ItemStack {
    let screen = player.current_screen_handler.lock();
    let screen = screen
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let screen = screen.lock();
    let screen = screen.unwrap_or_else(std::sync::PoisonError::into_inner);
    let cursor = screen.get_behaviour().cursor_stack.lock();
    cursor
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// While the plugin is missing, nobody gets at the items. Afterwards everything goes on.
pub async fn test_custom_container_waits_for_its_plugin(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let middle = BlockPos::new(2, 2, 2);
    let crucible = Crucible::place(&test, middle).await?;
    let (above, below) = (middle.up(), middle.down());
    let gold = ItemStack::new(3, &Item::GOLD_INGOT);
    crucible.container.set_stack(BRONZE, gold);
    let taken_back = crucible
        .server
        .container_kinds
        .unregister(PLUGIN, |kind| kind == crucible.container.kind_name());
    test.assert_true(taken_back, "There was no such kind")?;
    for position in [above, below] {
        test.set_block(&position, hopper(FacingHopper::Down))
            .await?;
    }
    test.set_container_item(&above, 0, "minecraft:iron_ingot", 1)
        .await?;
    let player = test
        .spawn_simulated_player(
            "LostSmelter",
            Vector3::new(1.5, 1.0, 1.5),
            GameMode::Survival,
        )
        .await?;
    let used = player.use_block(&test.absolute_pos(&middle), Hand::Right);
    test.assert_true(used.is_err(), "The crucible opened without its plugin")?;

    test.start_sequence()
        .then_idle(20)
        .then_execute(move |test| {
            let crucible = crucible.clone();
            async move {
                test.assert_container_empty(&below).await?;
                test.assert_container_contains_count(&above, "minecraft:iron_ingot", 1)
                    .await?;
                test.assert_true(crucible.count(BRONZE) == 3, "The items are gone")?;
                let kind = self::crucible(crucible.container.kind_name()).map_err(failed)?;
                // The hoppers wait by now and have to notice that the plugin is back.
                crucible
                    .server
                    .container_kinds
                    .register(PLUGIN, kind)
                    .map_err(failed)
            }
        })
        .then_idle(30)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&below, "minecraft:gold_ingot", 3)
                .await?;
            test.assert_container_empty(&above).await
        })
        .then_succeed();
    Ok(())
}

/// Water in the cauldron, a comparator, a piston and commands meet a block that has a container.
pub async fn test_custom_container_stays_with_its_block(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let middle = BlockPos::new(2, 1, 2);
    let crucible = Crucible::place(&test, middle).await?;
    test.execute_command(&middle, "setblock ~ ~ ~ minecraft:water_cauldron[level=2]")
        .await?;
    test.assert_false(
        crucible.container.is_removed(),
        "Water in the cauldron took the container away",
    )?;

    let (comparator, wire) = (BlockPos::new(2, 1, 3), BlockPos::new(2, 1, 4));
    let mut properties = ComparatorLikeProperties::default(&Block::COMPARATOR);
    properties.facing = HorizontalFacing::North;
    let state = rotated(&test, properties.to_state_id(&Block::COMPARATOR)).await?;
    test.set_block(&comparator, state).await?;
    test.set_block_default(&wire, &Block::REDSTONE_WIRE).await?;
    crucible
        .container
        .set_stack(IRON, ItemStack::new(16, &Item::IRON_INGOT));

    let (piston, power) = (BlockPos::new(1, 1, 2), BlockPos::new(1, 2, 2));
    let mut properties = StickyPistonLikeProperties::default(&Block::PISTON);
    properties.facing = Facing::East;
    properties.extended = false;
    let state = rotated(&test, properties.to_state_id(&Block::PISTON)).await?;
    test.set_block(&piston, state).await?;
    test.set_block_default(&power, &Block::REDSTONE_BLOCK)
        .await?;

    test.start_sequence()
        .then_idle(5)
        .then_execute(move |test| {
            let crucible = crucible.clone();
            async move {
                test.assert_block_present(&middle, &Block::WATER_CAULDRON)
                    .await?;
                // One of five slots is full: 14 * 1/5 + 1.
                let wire = test.block_state_id(&wire).await;
                let signal = RedstoneWireLikeProperties::from_state_id(wire).power;
                test.assert_true(signal == 3, format!("The comparator says {signal}"))?;

                test.execute_command(&middle, "clone ~ ~ ~ ~ ~ ~ ~ ~2 ~ replace move")
                    .await?;
                let moved = crucible
                    .world
                    .get_custom_container(&test.absolute_pos(&middle.up().up()))
                    .ok_or_else(|| failed("The container did not move along"))?;
                test.assert_true(
                    moved.get_stack(IRON).item_count == 16
                        && moved.kind_name() == crucible.container.kind_name(),
                    "The moved container is not the same",
                )?;
                test.assert_true(
                    crucible.container.is_removed(),
                    "The container is still at its old place as well",
                )?;
                test.assert_item_entity_not_present("minecraft:iron_ingot", &middle, 2.0)
                    .await?;
                test.set_block_default(&middle.up().up(), &Block::CHEST)
                    .await?;
                test.assert_true(moved.is_removed(), "The container stayed in a chest")?;
                test.assert_item_entity_count("minecraft:iron_ingot", &middle, 3.0, 16)
                    .await
            }
        })
        .then_succeed();
    Ok(())
}

/// Hoppers find a container on an entity, a click opens it, and its items fall out in the end.
pub async fn test_custom_container_works_on_an_entity(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let (above, middle, below) = (
        BlockPos::new(2, 3, 2),
        BlockPos::new(2, 2, 2),
        BlockPos::new(2, 1, 2),
    );
    for position in [above, below] {
        test.set_block(&position, hopper(FacingHopper::Down))
            .await?;
    }
    for (slot, item, count) in [
        (0, "minecraft:iron_ingot", 1),
        (1, "minecraft:copper_ingot", 4),
    ] {
        test.set_container_item(&above, slot, item, count).await?;
    }
    let (world, _, name) = register(&test)?;
    // It has no gravity and does nothing by itself.
    let stand = test
        .spawn_entity("minecraft:interaction", Vector3::new(2.5, 2.0, 2.5))
        .await?;
    let entity = world.get_entity_by_id(stand.entity_id());
    let entity = entity.ok_or_else(|| failed("The entity is missing"))?;
    let container = world
        .place_container_on(entity.as_ref(), &name)
        .map_err(failed)?;
    container.set_stack(FUEL, ItemStack::new(1, &Item::COAL));
    let player = test
        .spawn_simulated_player(
            "EntitySmelter",
            Vector3::new(1.5, 1.0, 1.5),
            GameMode::Survival,
        )
        .await?;
    player.interact_with(&stand, Hand::Right)?;
    test.assert_true(
        container.viewers().len() == 1,
        "The click did not open the container",
    )?;
    let player = player.entity_id();

    test.start_sequence()
        .then_idle(110)
        .then_execute(move |test| {
            let (container, world, entity) = (container.clone(), world.clone(), entity.clone());
            async move {
                test.assert_container_contains_count(&below, "minecraft:gold_ingot", 4)
                    .await?;
                test.assert_container_contains_count(&below, "minecraft:gravel", 1)
                    .await?;
                test.assert_container_empty(&above).await?;
                let copper = container.get_stack(COPPER).item_count;
                test.assert_true(copper == 1, format!("{copper} copper is left"))?;
                test.set_air(&below).await?;
                world.remove_entity(entity.as_ref());
                test.assert_item_entity_count("minecraft:copper_ingot", &middle, 2.0, 1)
                    .await
            }
        })
        .then_idle(3)
        .then_execute(move |test| async move { assert_screens_closed(&test, &[player]) })
        .then_succeed();
    Ok(())
}
