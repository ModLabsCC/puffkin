use std::sync::Arc;

use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::screen::WindowType;
use puffkin_data::{Block, BlockDirection};
use puffkin_inventory::slot_rules::Faces;
use puffkin_inventory::{Clearable, Inventory};
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::codec::recipe::{OwnedRecipeIngredient, StackIngredient};
use puffkin_util::math::position::BlockPos;
use puffkin_util::text::TextComponent;
use puffkin_world::world::BlockFlags;
use rustc_hash::FxHashSet;
use uuid::Uuid;

use super::kind::closed;
use super::{
    ContainerHolder, ContainerKind, ContainerKinds, ContainerPlace, ContainerRecipe,
    CustomContainer, RecipePart, SAVED_IN_ENTITY, SlotKind, SlotRole, Work, lock,
};
use crate::entity::EntityBase;
use crate::entity::r#type::{change_entity_data, from_type};
use crate::entity::vehicle::minecart::AbstractMinecart;
use crate::server::Server;
use crate::test_support::{server, world, world_in_dimension};
use crate::world::World;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const NAME: &str = "example:crucible";
const POS: BlockPos = BlockPos::new(8, 64, 8);

fn slot(role: SlotRole) -> SlotKind {
    let down = Faces::NONE.with(BlockDirection::Down);
    SlotKind {
        role,
        accepts: None,
        max_count: 64,
        insert: down,
        extract: down,
    }
}

const fn part<T>(item: T) -> RecipePart<T> {
    RecipePart { item, slot: None }
}

fn item(name: &str) -> OwnedRecipeIngredient {
    OwnedRecipeIngredient::Simple(name.to_owned())
}

fn some(count: u8, items: OwnedRecipeIngredient) -> OwnedRecipeIngredient {
    OwnedRecipeIngredient::Stack(Box::new(StackIngredient {
        items,
        count,
        components: None,
    }))
}

/// Three slots for inputs and one for the output. The fifth one is for nobody.
fn kind(recipes: Vec<ContainerRecipe>) -> Result<ContainerKind, String> {
    let roles = [
        SlotRole::Input,
        SlotRole::Input,
        SlotRole::Input,
        SlotRole::Output,
    ];
    let slots = roles.into_iter().map(slot).enumerate().collect();
    let title = TextComponent::empty();
    let mut kind = ContainerKind::new(NAME.to_owned(), title, WindowType::Hopper, slots)?;
    for recipe in recipes {
        kind.add_recipe(recipe)?;
    }
    Ok(kind)
}

fn recipe(inputs: Vec<OwnedRecipeIngredient>, output: ItemStack) -> ContainerRecipe {
    ContainerRecipe {
        id: format!("example:{}", output.item.registry_key),
        inputs: inputs.into_iter().map(part).collect(),
        outputs: vec![part(output)],
        time: 5,
    }
}

fn bronze() -> ContainerRecipe {
    let inputs = vec![
        some(3, item("minecraft:copper_ingot")),
        item("minecraft:iron_ingot"),
    ];
    recipe(inputs, ItemStack::new(4, &Item::GOLD_INGOT))
}

fn counts(container: &CustomContainer) -> [u8; 4] {
    [0, 1, 2, 3].map(|slot| container.get_stack(slot).item_count)
}

fn place(world: &Arc<World>) -> ContainerPlace {
    ContainerPlace {
        world: world.clone(),
        holder: ContainerHolder::Block(POS),
    }
}

#[tokio::test]
async fn a_recipe_takes_its_inputs_from_every_slot() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let place = place(&world);
    let kinds = ContainerKinds::default();
    // Both inputs of the second recipe accept iron, so one ingot is not enough.
    let metals = ["minecraft:iron_ingot", "minecraft:gold_ingot"];
    let any = OwnedRecipeIngredient::OneOf(metals.map(ToOwned::to_owned).to_vec());
    let anvil = recipe(
        vec![item("minecraft:iron_ingot"), any],
        ItemStack::new(1, &Item::ANVIL),
    );
    kinds.register("example", kind(vec![bronze(), anvil])?)?;
    let container = Arc::new(CustomContainer::new(&kinds.find(NAME)));
    let run = |stacks: [(u8, &'static Item); 3]| {
        container.clear();
        for (slot, (count, item)) in stacks.into_iter().enumerate() {
            container.set_stack(slot, ItemStack::new(count, item));
        }
        for _ in 0..5 {
            container.tick(&place);
        }
        (counts(&container), container.get_stack(3).item)
    };
    let (copper, iron) = (&Item::COPPER_INGOT, &Item::IRON_INGOT);
    assert_eq!(
        run([(2, copper), (1, iron), (2, copper)]),
        ([0, 0, 1, 4], &Item::GOLD_INGOT)
    );
    assert_eq!(
        run([(2, copper), (1, iron), (0, copper)]),
        ([2, 1, 0, 0], &Item::AIR)
    );
    assert_eq!(
        run([(1, iron), (0, copper), (1, iron)]),
        ([0, 0, 0, 1], &Item::ANVIL)
    );

    world.shutdown().await?;
    Ok(())
}

#[tokio::test]
async fn results_wait_until_all_of_them_have_room() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let place = place(&world);
    let kinds = ContainerKinds::default();
    kinds.register("example", kind(vec![bronze()])?)?;
    let container = Arc::new(CustomContainer::new(&kinds.find(NAME)));
    container.set_stack(0, ItemStack::new(6, &Item::COPPER_INGOT));
    container.set_stack(1, ItemStack::new(2, &Item::IRON_INGOT));
    container.set_stack(3, ItemStack::new(61, &Item::GOLD_INGOT));
    // Nobody can use the last slot, so what a command left there doesn't matter.
    container.set_stack(4, ItemStack::new(64, &Item::DIRT));
    let run = |ticks| {
        for _ in 0..ticks {
            container.tick(&place);
        }
        counts(&container)
    };

    assert_eq!(run(20), [6, 2, 0, 61]);
    assert!(!container.has_work());
    container.set_stack(3, ItemStack::new(60, &Item::GOLD_INGOT));
    assert!(container.has_work());
    assert_eq!(run(4), [6, 2, 0, 60]);
    // Somebody fills it in the last moment.
    container.set_stack(3, ItemStack::new(62, &Item::GOLD_INGOT));
    assert_eq!(run(1), [6, 2, 0, 62]);
    container.set_stack(3, ItemStack::EMPTY.clone());
    assert_eq!(run(10), [0, 0, 0, 8]);

    world.shutdown().await?;
    Ok(())
}

/// A plugin can keep one whose chunk is saved and unloaded. What it took out would be doubled.
#[test]
fn nobody_changes_a_removed_container() -> TestResult {
    let kinds = ContainerKinds::default();
    kinds.register("example", kind(vec![bronze()])?)?;
    let container = CustomContainer::new(&kinds.find(NAME));
    container.set_stack(0, ItemStack::new(3, &Item::COPPER_INGOT));
    container.remove();

    assert!(container.remove_stack(0).is_empty());
    assert!(container.remove_stack_specific(0, 1).is_empty());
    container.set_stack(1, ItemStack::new(1, &Item::IRON_INGOT));
    container.clear();
    assert_eq!(counts(&container), [3, 0, 0, 0]);
    Ok(())
}

/// Starts a server in a folder, with the chunk of the container loaded and nothing else done.
async fn start(
    folder: &tempfile::TempDir,
    has_plugin: bool,
) -> Result<(Arc<Server>, Arc<World>), Box<dyn std::error::Error>> {
    let server = server(folder).await?;
    if has_plugin {
        let kind = kind(vec![bronze()])?;
        server.container_kinds.register("example", kind)?;
    }
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let load = world.level.get_or_fetch_chunk(POS.chunk_position(), |_| ());
    load.await;
    Ok((server, world))
}

#[tokio::test(flavor = "multi_thread")]
async fn containers_are_the_same_after_a_restart() -> TestResult {
    let folder = tempfile::tempdir()?;
    let (server, world) = start(&folder, true).await?;
    let cauldron = Block::CAULDRON.default_state.id;
    world.set_block_state(&POS, cauldron, BlockFlags::empty());
    let container = world.place_container(POS, NAME)?;
    container.set_stack(0, ItemStack::new(3, &Item::COPPER_INGOT));
    container.set_stack(2, ItemStack::new(1, &Item::IRON_INGOT));
    container.set_data("example", "owner", Some(NbtTag::Int(7)));
    for _ in 0..3 {
        container.tick(&place(&world));
    }
    let progress = Work {
        recipe: Some("example:gold_ingot".to_owned()),
        spent: 3,
        total: 5,
        ..Work::default()
    };
    assert_eq!(container.work(), progress);
    let before = container.to_nbt();
    server.shutdown().await;

    // The plugin is missing the first time.
    for has_plugin in [false, true] {
        let (server, world) = start(&folder, has_plugin).await?;
        assert_eq!(world.get_block_state_id(&POS), cauldron);
        assert!(world.get_block_entity(&POS).is_some());
        let container = world.get_custom_container(&POS).ok_or("no container")?;
        assert_eq!(container.to_nbt(), before);
        assert_eq!(container.data("example", "owner"), Some(NbtTag::Int(7)));
        for _ in 0..2 {
            container.tick(&place(&world));
        }
        if has_plugin {
            assert_eq!(counts(&container), [0, 0, 0, 4]);
        } else {
            assert_eq!(container.to_nbt(), before);
            let copper = ItemStack::new(1, &Item::COPPER_INGOT);
            assert!(!container.is_valid_slot_for(1, &copper));
            assert_eq!(container.slot_rule(0), Some(closed()));
        }
        server.shutdown().await;
    }

    // Without the plugin, and before anybody asked for the container.
    let (server, world) = start(&folder, false).await?;
    world.set_block_state(&POS, Block::AIR.default_state.id, BlockFlags::NOTIFY_ALL);
    assert!(world.get_block_entity(&POS).is_none());
    assert_eq!(dropped(&world), [(4, &Item::GOLD_INGOT)]);
    server.shutdown().await;
    Ok(())
}

fn spawn(world: &Arc<World>, entity_type: &'static EntityType) -> Arc<dyn EntityBase> {
    let entity = from_type(entity_type, POS.to_centered_f64(), world, Uuid::new_v4());
    world.add_entity_silent(entity.clone());
    entity
}

fn container_of(
    world: &World,
    entity: &Arc<dyn EntityBase>,
) -> Result<Arc<CustomContainer>, &'static str> {
    let entity = world.get_entity_by_uuid(entity.get_entity().entity_uuid);
    let entity = entity.ok_or("the entity is gone")?;
    let container = entity.get_entity().get_custom_container();
    container.ok_or("it has no container")
}

fn dropped(world: &World) -> Vec<(u8, &'static Item)> {
    let entities = world.entities.load();
    let dropped = entities.iter().filter_map(|entity| {
        let stack = lock(entity.get_item_entity()?.get_item_stack()).clone();
        Some((stack.item_count, stack.item))
    });
    dropped.collect()
}

#[tokio::test]
async fn a_container_goes_where_its_entity_goes() -> TestResult {
    let folders = [tempfile::tempdir()?, tempfile::tempdir()?];
    let world = world(&folders[0]);
    let nether = world_in_dimension(&folders[1], Dimension::THE_NETHER);
    for world in [&world, &nether] {
        let kinds = &world.container_kinds;
        kinds.register("example", kind(vec![bronze()])?)?;
    }
    let chunk = POS.chunk_position();
    world.level.mark_chunks_as_newly_watched(&[chunk]);
    let entities = world.level.get_entity_chunk(chunk).await;
    world.activate_entity_chunk(&entities);
    let active = std::iter::once(chunk).collect();

    let cart = spawn(&world, &EntityType::MINECART);
    let container = world.place_container_on(cart.as_ref(), NAME)?;
    let again = world.place_container_on(cart.as_ref(), NAME)?;
    assert!(Arc::ptr_eq(&container, &again));
    container.set_stack(0, ItemStack::new(7, &Item::COPPER_INGOT));
    container.set_stack(1, ItemStack::new(1, &Item::IRON_INGOT));
    for _ in 0..3 {
        world.tick_containers_on_entities(&active);
    }
    assert_eq!(container.work().spent, 3);
    world.tick_containers_on_entities(&FxHashSet::default());
    assert_eq!(container.work().spent, 3);
    let before = container.to_nbt();

    // Its chunk unloads and loads again.
    let unwatched = world.level.mark_chunks_as_not_watched([chunk]);
    world.remove_entities_in_chunks(&unwatched).await;
    assert!(world.entities.load().is_empty());
    assert!(container.remove_stack(0).is_empty());
    let entities = world.level.get_entity_chunk(chunk).await;
    world.activate_entity_chunk(&entities);
    let loaded = container_of(&world, &cart)?;
    assert_eq!(loaded.to_nbt(), before);

    // It goes through a portal.
    let cart = world.get_entity_by_uuid(cart.get_entity().entity_uuid);
    let cart = cart.ok_or("the minecart is gone")?;
    cart.teleport(POS.to_centered_f64(), None, None, nether.clone());
    assert!(world.entities.load().is_empty());
    assert!(loaded.remove_stack(0).is_empty());
    let moved = container_of(&nether, &cart)?;
    assert_eq!(moved.to_nbt(), before);
    for _ in 0..2 {
        nether.tick_containers_on_entities(&active);
    }
    assert_eq!(counts(&moved), [4, 0, 0, 4]);

    let cart = nether.get_entity_by_uuid(cart.get_entity().entity_uuid);
    nether.discard_entity(cart.ok_or("the minecart is gone")?.as_ref());
    let items = [(4, &Item::COPPER_INGOT), (4, &Item::GOLD_INGOT)];
    assert_eq!(dropped(&nether), items);
    assert!(dropped(&world).is_empty());

    world.level.shutdown().await;
    nether.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn commands_change_the_container_of_an_entity() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    world
        .container_kinds
        .register("example", kind(vec![bronze()])?)?;
    let chest = spawn(&world, &EntityType::CHEST_MINECART);
    assert!(world.place_container_on(chest.as_ref(), NAME).is_err());

    let cart = spawn(&world, &EntityType::MINECART);
    let container = world.place_container_on(cart.as_ref(), NAME)?;
    container.set_stack(0, ItemStack::new(64, &Item::COPPER_INGOT));
    // Somebody can look into it, so it only becomes another one if something is different.
    change_entity_data(cart.as_ref(), |data| data.put_bool("Silent", true));
    assert!(Arc::ptr_eq(&container, &container_of(&world, &cart)?));
    // 14 * 1/4 + 1, for one of the four slots.
    let cart_as_seen = cart.cast_any().downcast_ref::<AbstractMinecart>();
    let signal = cart_as_seen.and_then(AbstractMinecart::container_signal);
    assert_eq!(signal, Some(4));

    change_entity_data(cart.as_ref(), |data| {
        let Some(NbtTag::Compound(saved)) = data.child_tags.get_mut(SAVED_IN_ENTITY) else {
            return;
        };
        saved.child_tags.remove("Items");
    });
    let emptied = container_of(&world, &cart)?;
    assert!(container.is_removed());
    assert!(emptied.is_empty());
    emptied.set_stack(0, ItemStack::new(1, &Item::COPPER_INGOT));
    change_entity_data(cart.as_ref(), |data| {
        data.child_tags.remove(SAVED_IN_ENTITY);
    });
    assert!(emptied.is_removed());
    assert!(container_of(&world, &cart).is_err());
    assert!(dropped(&world).is_empty());

    world.level.shutdown().await;
    Ok(())
}
