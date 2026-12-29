use std::sync::PoisonError;

use crate::test_support;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::entity::EntityBase;
use puffkin_core::server::recipe::DynamicRecipe;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_data::recipes::RecipeCategoryTypes;
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::Inventory;
use puffkin_protocol::ClientPacket;
use puffkin_protocol::codec::recipe::{
    OwnedCookingRecipe, OwnedCookingRecipeType, OwnedCraftingRecipe, OwnedRecipeIngredient,
    OwnedRecipeResult, OwnedStonecutterRecipe,
};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::CRecipeBookAdd;
use puffkin_protocol::java::server::play::{SPlaceRecipe, SUseItemOn};
use puffkin_protocol::ser::NetworkReadExt;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

fn added_recipes() -> Vec<DynamicRecipe> {
    let ingredient = |item: &str| OwnedRecipeIngredient::Simple(format!("minecraft:{item}"));
    let result = || OwnedRecipeResult {
        item_id: "minecraft:coal".into(),
        count: 1,
        stack: None,
    };
    let cooking = |id: &str, item: &str| OwnedCookingRecipe {
        recipe_id: id.into(),
        category: RecipeCategoryTypes::Misc,
        group: None,
        ingredient: ingredient(item),
        cooking_time: 200,
        experience: 0.0,
        result: result(),
    };

    vec![
        // The recipe book leaves this one out, so it has no number.
        DynamicRecipe::Stonecutting(OwnedStonecutterRecipe {
            recipe_id: "test:cut".into(),
            group: None,
            ingredient: ingredient("stick"),
            result: result(),
        }),
        DynamicRecipe::Crafting(OwnedCraftingRecipe::Shapeless {
            recipe_id: Some("test:craft".into()),
            category: RecipeCategoryTypes::Misc,
            group: None,
            ingredients: vec![ingredient("feather")],
            result: result(),
        }),
        DynamicRecipe::Cooking(OwnedCookingRecipeType::Blasting(cooking(
            "test:blast",
            "feather",
        ))),
        DynamicRecipe::Cooking(OwnedCookingRecipeType::Smelting(cooking(
            "test:smelt",
            "stick",
        ))),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_click_in_the_recipe_book_places_added_recipes() -> Result<(), Box<dyn std::error::Error>>
{
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Cook")?;
    let client = player.client.java().ok_or("missing Java client")?;
    server.recipe_manager.set_recipes(added_recipes());
    let mut book = Vec::new();
    CRecipeBookAdd::new(true, &[]).write_packet_data(&mut book, &CURRENT_MC_VERSION)?;
    let built_in = book.as_slice().get_var_int()?.0;
    let [craft, blast, smelt] = [built_in, built_in + 1, built_in + 2];

    let click = |display: i32| {
        let packet = SPlaceRecipe {
            container_id: 0,
            recipe_display_id: VarInt(display),
            use_max_items: false,
        };
        client.handle_place_recipe(&server, &player, &packet);
    };
    let inventory = player.inventory();
    inventory.set_stack(0, ItemStack::new(3, &Item::FEATHER));
    inventory.set_stack(1, ItemStack::new(3, &Item::STICK));

    click(craft);
    let grid = {
        let screen = player
            .current_screen_handler
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let screen = screen.lock().unwrap_or_else(PoisonError::into_inner);
        screen.get_behaviour().slots[1].get_inventory()
    };
    let placed = grid.get_stack(0);
    assert_eq!((placed.item, placed.item_count), (&Item::FEATHER, 1));

    let furnace = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(furnace.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &furnace,
        Block::FURNACE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    player.set_client_loaded(true);
    player.teleport(Vector3::new(8.5, 64.0, 10.5), None, None, player.world());
    let open = SUseItemOn {
        hand: VarInt(0),
        position: furnace,
        face: VarInt(BlockDirection::South.to_index().into()),
        cursor_pos: Vector3::new(0.5, 0.5, 1.0),
        inside_block: false,
        is_against_world_border: false,
        sequence: VarInt(1),
    };
    client.handle_use_item_on(&player, &open, &server)?;
    let furnace = world
        .get_block_entity(&furnace)
        .and_then(BlockEntity::get_inventory)
        .ok_or("missing furnace")?;

    click(blast);
    assert!(furnace.get_stack(0).is_empty(), "a furnace does not blast");
    for count in 1..=2 {
        click(smelt);
        let placed = furnace.get_stack(0);
        assert_eq!((placed.item, placed.item_count), (&Item::STICK, count));
    }
    assert_eq!(inventory.get_stack(1).item_count, 1);
    server.shutdown().await;
    Ok(())
}
