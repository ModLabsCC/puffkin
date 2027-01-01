use std::sync::{Arc, Mutex};

use crate::test_support;
use puffkin_core::command::CommandSender;
use puffkin_core::entity::EntityBase;
use puffkin_core::item::ItemBehaviour;
use puffkin_core::plugin::api::gui::{PluginGui, PluginInventory, PluginScreenHandler};
use puffkin_data::data_component_impl::RecipesImpl;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::packet::clientbound::play::{
    PLACE_GHOST_RECIPE, RECIPE_BOOK_ADD, RECIPE_BOOK_REMOVE, UPDATE_RECIPES,
};
use puffkin_data::recipes::{CookingRecipeType, RecipeCategoryTypes};
use puffkin_data::screen::WindowType;
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::Inventory;
use puffkin_inventory::crafting::recipe_provider::RecipeProvider;
use puffkin_items::knowledge_book::KnowledgeBookItem;
use puffkin_protocol::ClientPacket;
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, OwnedCookingRecipe, OwnedCookingRecipeType, OwnedCraftingRecipe,
    OwnedRecipeIngredient, OwnedRecipeResult, OwnedStonecutterRecipe,
};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::{
    CKeepAlive, CRecipeBookAdd, CRecipeBookGive, CRecipeBookRemove, DisplayedRecipe,
    displayed_recipes,
};
use puffkin_protocol::java::packet_decoder::TCPNetworkDecoder;
use puffkin_protocol::java::server::play::{SPlaceRecipe, SUseItemOn};
use puffkin_protocol::ser::{NetworkReadExt, NetworkWriteExt, WritingError};
use puffkin_util::Hand;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

/// Clients name a recipe by its number in the recipe book, which leaves out stonecutting.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn added_recipes_fill_the_furnace_and_the_grid() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Cook")?;
    let pos = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos,
        Block::FURNACE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    player.set_client_loaded(true);
    player.get_entity().set_pos(Vector3::new(8.5, 64.0, 10.5));

    let ingredient = |id: &str| OwnedRecipeIngredient::Simple(id.to_owned());
    let result = || OwnedRecipeResult {
        item_id: "minecraft:emerald".to_owned(),
        count: 1,
        stack: None,
    };
    let cooking = |ingredient| OwnedCookingRecipe {
        recipe_id: "test:cooking".to_owned(),
        category: RecipeCategoryTypes::Misc,
        group: None,
        show_notification: true,
        ingredient,
        cooking_time: 100,
        experience: 0.0,
        result: result(),
    };
    server.recipe_manager.add_recipes([
        DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
            recipe_id: "test:cut".to_owned(),
            group: None,
            ingredient: ingredient("minecraft:dirt"),
            result: result(),
        }),
        DynamicRecipe::Cooking(OwnedCookingRecipeType::Blasting(cooking(ingredient(
            "minecraft:stick",
        )))),
        DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(cooking(ingredient(
            "minecraft:stick",
        )))),
        DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
            recipe_id: Some("test:craft".to_owned()),
            category: RecipeCategoryTypes::Misc,
            group: None,
            show_notification: true,
            ingredients: vec![ingredient("minecraft:apple")],
            result: result(),
        }),
    ]);
    let mut book = Vec::new();
    CRecipeBookAdd::new(true, &[]).write_packet_data(&mut book, &CURRENT_MC_VERSION)?;
    let first_added = book.as_slice().get_var_int()?.0;

    let client = player.client.java().ok_or("missing Java client")?;
    let click = |added: i32| {
        let packet = SPlaceRecipe {
            container_id: 0,
            recipe_display_id: VarInt(first_added + added),
            use_max_items: false,
        };
        client.handle_place_recipe(&server, &player, &packet);
    };
    let input = |slot: usize| {
        let screen = player.current_screen_handler.lock().unwrap().clone();
        let inventory = screen.lock().unwrap().get_behaviour().slots[slot].get_inventory();
        inventory.get_stack(0)
    };

    player
        .inventory()
        .set_stack(9, ItemStack::new(3, &Item::APPLE));
    player
        .inventory()
        .set_stack(10, ItemStack::new(3, &Item::STICK));
    click(2);
    assert_eq!(input(1).item, &Item::APPLE);

    client.handle_use_item_on(
        &player,
        &SUseItemOn {
            hand: VarInt(0),
            position: pos,
            face: VarInt(BlockDirection::Up.to_index().into()),
            cursor_pos: Vector3::new(0.5, 1.0, 0.5),
            inside_block: false,
            is_against_world_border: false,
            sequence: VarInt(1),
        },
        &server,
    )?;
    // Only for blast furnaces
    click(0);
    assert!(input(0).is_empty());
    click(1);
    click(1);
    let smelted = input(0);
    assert_eq!((smelted.item, smelted.item_count), (&Item::STICK, 2));
    assert_eq!(player.inventory().get_stack(10).item_count, 1);
    Ok(())
}

/// Without all ingredients the grid stays empty, and the client shows the recipe in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recipes_without_enough_items_are_only_shown() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Poor")?;
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let ingredient = |id: &str| OwnedRecipeIngredient::Simple(id.to_owned());
    server
        .recipe_manager
        .add_recipe(DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
            recipe_id: Some("test:craft".to_owned()),
            category: RecipeCategoryTypes::Misc,
            group: None,
            show_notification: true,
            ingredients: vec![ingredient("minecraft:apple"), ingredient("minecraft:stick")],
            result: OwnedRecipeResult {
                item_id: "minecraft:emerald".to_owned(),
                count: 1,
                stack: None,
            },
        }));
    let recipes = server.recipe_manager.recipes();
    let (number, _) = displayed_recipes(&recipes).last().ok_or("no recipes")?;
    let click = || {
        let packet = SPlaceRecipe {
            container_id: 0,
            recipe_display_id: VarInt(number),
            use_max_items: false,
        };
        client.handle_place_recipe(&server, &player, &packet);
    };
    let inventory = player.inventory();
    let grid = player
        .current_screen_handler
        .lock()
        .unwrap()
        .lock()
        .unwrap()
        .get_behaviour()
        .slots[1]
        .get_inventory();
    let in_grid = || [0, 1].map(|slot| grid.get_stack(slot).item_count);

    inventory.set_stack(9, ItemStack::new(3, &Item::APPLE));
    grid.set_stack(3, ItemStack::new(1, &Item::DIRT));
    click();
    assert!(grid.is_empty());
    assert_eq!(inventory.count_item(&Item::APPLE), 3);
    assert_eq!(inventory.count_item(&Item::DIRT), 1);

    inventory.set_stack(10, ItemStack::new(1, &Item::STICK));
    for _ in 0..2 {
        click();
        assert_eq!(in_grid(), [1, 1]);
        assert_eq!(inventory.count_item(&Item::APPLE), 2);
    }

    assert!(client.try_send_packet(&CKeepAlive::new(1)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let shown: Vec<_> = packets
        .iter()
        .filter(|packet| packet.id == PLACE_GHOST_RECIPE.0)
        .collect();
    assert_eq!(shown.len(), 1);
    // The inventory, a shapeless recipe with two ingredients that are items, then the result and
    // the crafting table
    let mut expected = vec![0, 0, 2];
    for item in [&Item::APPLE, &Item::STICK] {
        expected.push(4);
        expected.write_var_int(&VarInt(i32::from(item.id)))?;
    }
    expected.push(5);
    expected.write_var_int(&VarInt(i32::from(Item::EMERALD.id)))?;
    expected.extend([1, 0, 0, 4]);
    expected.write_var_int(&VarInt(i32::from(Item::CRAFTING_TABLE.id)))?;
    assert_eq!(&shown[0].payload[..], expected);
    Ok(())
}

/// The menu of a plugin that looks like a furnace isn't one, and its items are not for players.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recipe_book_leaves_the_menus_of_plugins_alone() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Winner")?;
    let gui = PluginGui {
        window_type: WindowType::Furnace,
        title: TextComponent::text("Prize"),
        inventory: Arc::new(PluginInventory::new(3)),
        allow_grab_items: false,
        allow_put_items: false,
        free_slots: Vec::new(),
        owner: None,
    };
    gui.inventory
        .set_stack(0, ItemStack::new(1, &Item::DIAMOND));
    let menu = PluginScreenHandler::new(1, &player.inventory, &gui);
    player.open_handled_screen_direct(Arc::new(Mutex::new(menu)), &gui.title);

    let recipes = server.recipe_manager.recipes();
    let is_smelting = |recipe: &DisplayedRecipe<'_>| {
        matches!(
            recipe,
            DisplayedRecipe::Cooking(CookingRecipeType::Smelting(_))
        )
    };
    let (number, _) = displayed_recipes(&recipes)
        .find(|(_, recipe)| is_smelting(recipe))
        .ok_or("no recipe for a furnace")?;
    let client = player.client.java().ok_or("missing Java client")?;
    client.handle_place_recipe(
        &server,
        &player,
        &SPlaceRecipe {
            container_id: 1,
            recipe_display_id: VarInt(number),
            use_max_items: false,
        },
    );
    assert_eq!(gui.inventory.get_stack(0).item, &Item::DIAMOND);
    assert_eq!(player.inventory().count_item(&Item::DIAMOND), 0);
    Ok(())
}

/// Giving or taking a recipe has to name it by the number that it got on join.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn given_and_taken_recipes_keep_their_number() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Reader")?;
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let crafting = |id: &str, ingredient: &str| {
        DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
            recipe_id: Some(id.to_owned()),
            category: RecipeCategoryTypes::Misc,
            group: Some(id.to_owned()),
            show_notification: true,
            ingredients: vec![OwnedRecipeIngredient::Simple(ingredient.to_owned())],
            result: OwnedRecipeResult {
                item_id: "minecraft:emerald".to_owned(),
                count: 1,
                stack: None,
            },
        })
    };
    let first = crafting("test:first", "minecraft:apple");
    let second = crafting("test:second", "minecraft:stick");
    server
        .recipe_manager
        .add_recipes([first.clone(), second.clone()]);
    let on_join = |added: &[DynamicRecipe]| {
        let mut payload = Vec::new();
        CRecipeBookAdd::new(true, added).write_packet_data(&mut payload, &CURRENT_MC_VERSION)?;
        Ok::<_, WritingError>(payload)
    };
    let without_second = on_join(std::slice::from_ref(&first))?;
    let with_second = on_join(&[first, second])?;
    let number = without_second.as_slice().get_var_int()?;
    // Without the flags of the recipe and of the packet
    let second_on_join = &with_second[without_second.len() - 1..with_second.len() - 2];

    let mut book = ItemStack::new(1, &Item::KNOWLEDGE_BOOK);
    book.set_data_component(RecipesImpl {
        recipes: vec!["test:second".into()].into(),
    });
    player.inventory().set_stack_in_hand(Hand::Right, book);

    let run = |command: &str| {
        let source = CommandSender::Console.into_source(&server);
        let dispatcher = server.command_dispatcher.load();
        dispatcher.execute_input(command, &source)
    };
    assert!(run("recipe give Reader test:second").is_ok_and(|given| given == 1));
    KnowledgeBookItem.normal_use_with_hand(&Item::KNOWLEDGE_BOOK, &player, 0.0, 0.0, Hand::Right);
    assert!(run("recipe take Reader test:second").is_ok_and(|taken| taken == 1));
    assert!(client.try_send_packet(&CKeepAlive::new(1)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let sent = |id: i32| {
        packets
            .iter()
            .filter(move |packet| packet.id == id)
            .map(|packet| packet.payload.as_ref())
            .collect::<Vec<_>>()
    };

    // One recipe with a notification and a highlight, added to the others
    let given = [&[1], second_on_join, &[3, 0]].concat();
    assert_eq!(sent(RECIPE_BOOK_ADD.0), [&given[..], &given[..]]);
    let mut taken = Vec::new();
    CRecipeBookRemove::new(&[number]).write_packet_data(&mut taken, &CURRENT_MC_VERSION)?;
    assert_eq!(sent(RECIPE_BOOK_REMOVE.0), [&taken[..]]);

    player
        .inventory()
        .set_stack(9, ItemStack::new(1, &Item::STICK));
    client.handle_place_recipe(
        &server,
        &player,
        &SPlaceRecipe {
            container_id: 0,
            recipe_display_id: number,
            use_max_items: false,
        },
    );
    assert!(player.inventory().get_stack(9).is_empty());
    Ok(())
}

/// Many changes in one tick, such as of a plugin that starts, are sent once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn players_get_the_recipes_again_after_a_change() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    server.tick();
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Reader")?;
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let recipes = &server.recipe_manager;
    for id in ["minecraft:oak_planks", "minecraft:glass"] {
        assert!(recipes.remove_recipe(id));
    }
    for _ in 0..2 {
        server.tick();
    }
    assert!(client.try_send_packet(&CKeepAlive::new(1)));

    let mut book = Vec::new();
    CRecipeBookGive::all(&recipes.recipes(), true)
        .write_packet_data(&mut book, &CURRENT_MC_VERSION)?;
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let of = |id: i32| packets.iter().filter(move |packet| packet.id == id);
    let books: Vec<_> = of(RECIPE_BOOK_ADD.0)
        .map(|packet| &packet.payload[..])
        .collect();
    assert!(books == [&book[..]], "sent {} recipe books", books.len());
    assert_eq!(of(UPDATE_RECIPES.0).count(), 1);
    Ok(())
}

/// What `*` gives and takes includes the recipes of the game, and leaves out the added ones that
/// the recipe book doesn't show.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn giving_all_recipes_counts_what_it_sends() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Reader")?;
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));
    server
        .recipe_manager
        .add_recipe(DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
            recipe_id: "test:cut".to_owned(),
            group: None,
            ingredient: OwnedRecipeIngredient::Simple("minecraft:dirt".to_owned()),
            result: OwnedRecipeResult {
                item_id: "minecraft:emerald".to_owned(),
                count: 1,
                stack: None,
            },
        }));

    let run = |command: &str| {
        let source = CommandSender::Console.into_source(&server);
        let dispatcher = server.command_dispatcher.load();
        dispatcher.execute_input(command, &source)
    };
    let given = run("recipe give Reader *").map_err(|_| "giving failed")?;
    let taken = run("recipe take Reader *").map_err(|_| "taking failed")?;
    assert!(client.try_send_packet(&CKeepAlive::new(1)));
    let packets =
        test_support::read_java_packets_through_marker(&mut decoder, CURRENT_MC_VERSION, 1).await?;
    let sent = packets
        .iter()
        .find(|packet| packet.id == RECIPE_BOOK_ADD.0)
        .ok_or("no recipes sent")?;
    let sent = sent.payload.as_ref().get_var_int()?.0;
    assert!(sent > 0);
    assert_eq!((given, taken), (sent, sent));
    Ok(())
}
