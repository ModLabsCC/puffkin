use crate::test_support;
use puffkin_core::entity::EntityBase;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::recipes::RecipeCategoryTypes;
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::Inventory;
use puffkin_protocol::ClientPacket;
use puffkin_protocol::codec::recipe::{
    DynamicRecipe, OwnedCookingRecipe, OwnedCookingRecipeType, OwnedCraftingRecipe,
    OwnedRecipeIngredient, OwnedRecipeResult, OwnedStonecutterRecipe,
};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::CRecipeBookAdd;
use puffkin_protocol::java::server::play::{SPlaceRecipe, SUseItemOn};
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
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
