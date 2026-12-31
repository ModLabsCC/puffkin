use puffkin_data::{
    Block, BlockDirection, BlockStateId,
    block_properties::{
        ChestLikeProperties, ChestType, CrafterLikeProperties, DispenserLikeProperties, Facing,
        FacingHopper, FurnaceLikeProperties, HopperLikeProperties, HorizontalFacing, Orientation,
        RedstoneWireLikeProperties,
    },
};
use puffkin_gametest::{GameTestContext, GameTestError, GameTestResult};
use puffkin_inventory::slot_rules::{Faces, SlotAccess, SlotRule};
use puffkin_nbt::NbtCompound;
use puffkin_util::{
    GameMode, Hand,
    math::{position::BlockPos, vector3::Vector3},
};

use super::redstone_computers::rotated;
use puffkin_core::server::server_test_manager::server_world;

fn hopper_state(facing: FacingHopper, enabled: bool) -> BlockStateId {
    let mut props = HopperLikeProperties::default(&Block::HOPPER);
    props.facing = facing;
    props.enabled = enabled;
    props.to_state_id(&Block::HOPPER)
}

pub async fn test_hopper_pulls_item_entity_from_above(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(4, 4, &Block::STONE).await?;
    let hopper = BlockPos::new(1, 1, 1);
    test.set_block(&hopper, hopper_state(FacingHopper::Down, true))
        .await?;
    test.spawn_item_at("minecraft:emerald", 1, Vector3::new(1.5, 2.2, 1.5))
        .await?;

    test.start_sequence()
        .then_idle(6)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&hopper, "minecraft:emerald", 1)
                .await?;
            test.assert_entity_not_present("minecraft:item").await
        })
        .then_succeed();
    Ok(())
}

/// Nothing can be sucked in through the block, but the item already lies in the bowl.
pub async fn test_hopper_takes_an_item_from_its_bowl(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(3, 4, 3).await?;
    test.build_floor(3, 3, &Block::STONE).await?;
    let hopper = BlockPos::new(1, 1, 1);
    test.set_block(&hopper, hopper_state(FacingHopper::Down, true))
        .await?;
    test.set_block_default(&BlockPos::new(1, 2, 1), &Block::STONE)
        .await?;
    test.spawn_item_at("minecraft:emerald", 1, Vector3::new(1.5, 1.7, 1.5))
        .await?;
    test.succeed_when(move |test| async move {
        test.assert_container_contains_count(&hopper, "minecraft:emerald", 1)
            .await
    })?;
    Ok(())
}

pub async fn test_hopper_pulls_from_chest_above(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(4, 4, &Block::STONE).await?;
    let hopper = BlockPos::new(1, 1, 1);
    let top_chest = BlockPos::new(1, 2, 1);
    test.set_block(&hopper, hopper_state(FacingHopper::North, true))
        .await?;
    test.set_block_default(&top_chest, &Block::CHEST).await?;
    test.set_container_item(&top_chest, 0, "minecraft:gold_ingot", 2)
        .await?;

    test.start_sequence()
        .then_idle(12)
        .then_execute(move |test| async move {
            test.assert_container_empty(&top_chest).await?;
            test.assert_container_contains_count(&hopper, "minecraft:gold_ingot", 2)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_hopper_pushes_sideways_into_barrel(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let hopper = BlockPos::new(1, 1, 1);
    let barrel = BlockPos::new(2, 1, 1);
    test.set_block_default(&barrel, &Block::BARREL).await?;
    test.set_block(&hopper, hopper_state(FacingHopper::East, true))
        .await?;
    test.set_container_item(&hopper, 0, "minecraft:lapis_lazuli", 2)
        .await?;

    test.start_sequence()
        .then_idle(12)
        .then_execute(move |test| async move {
            test.assert_container_empty(&hopper).await?;
            test.assert_container_contains_count(&barrel, "minecraft:lapis_lazuli", 2)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_hopper_chain_three_hoppers_to_chest(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(6, 4, 5).await?;
    test.build_floor(6, 4, &Block::STONE).await?;
    let h1 = BlockPos::new(1, 1, 1);
    let h2 = BlockPos::new(2, 1, 1);
    let h3 = BlockPos::new(3, 1, 1);
    let chest = BlockPos::new(4, 1, 1);

    test.set_block_default(&chest, &Block::CHEST).await?;
    test.set_block(&h3, hopper_state(FacingHopper::East, true))
        .await?;
    test.set_block(&h2, hopper_state(FacingHopper::East, true))
        .await?;
    test.set_block(&h1, hopper_state(FacingHopper::East, true))
        .await?;
    test.set_container_item(&h1, 0, "minecraft:quartz", 1)
        .await?;

    test.start_sequence()
        .then_idle(20)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&chest, "minecraft:quartz", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_hopper_locked_by_redstone_stops_transfer(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let hopper = BlockPos::new(1, 1, 1);
    let chest = BlockPos::new(2, 1, 1);
    test.set_block_default(&chest, &Block::CHEST).await?;
    test.set_block(&hopper, hopper_state(FacingHopper::East, true))
        .await?;
    // Power hopper from above before inserting item
    test.set_block_default(&BlockPos::new(1, 2, 1), &Block::REDSTONE_BLOCK)
        .await?;
    test.set_container_item(&hopper, 0, "minecraft:amethyst_shard", 2)
        .await?;

    test.start_sequence()
        .then_idle(10)
        .then_execute(move |test| async move {
            test.assert_container_empty(&chest).await?;
            test.assert_container_contains_count(&hopper, "minecraft:amethyst_shard", 2)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_hopper_unlocked_resumes_transfer(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let hopper = BlockPos::new(1, 1, 1);
    let chest = BlockPos::new(2, 1, 1);
    let power = BlockPos::new(1, 2, 1);
    test.set_block_default(&chest, &Block::CHEST).await?;
    test.set_block(&hopper, hopper_state(FacingHopper::East, true))
        .await?;
    test.set_block_default(&power, &Block::REDSTONE_BLOCK)
        .await?;
    test.set_container_item(&hopper, 0, "minecraft:redstone", 1)
        .await?;

    test.start_sequence()
        .then_idle(5)
        .then_execute(move |test| async move {
            test.assert_container_empty(&chest).await?;
            test.set_block_default(&power, &Block::AIR).await
        })
        .then_idle(10)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&chest, "minecraft:redstone", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_hopper_feeds_furnace_top_and_side(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let furnace = BlockPos::new(2, 1, 1);
    let top_hopper = BlockPos::new(2, 2, 1);
    let side_hopper = BlockPos::new(1, 1, 1);

    test.set_block_default(&furnace, &Block::FURNACE).await?;
    test.set_block(&top_hopper, hopper_state(FacingHopper::Down, true))
        .await?;
    test.set_block(&side_hopper, hopper_state(FacingHopper::East, true))
        .await?;
    test.set_container_item(&top_hopper, 0, "minecraft:raw_iron", 1)
        .await?;

    test.start_sequence()
        .then_idle(4)
        .then_execute(move |test| async move {
            test.set_container_item(&side_hopper, 0, "minecraft:coal", 1)
                .await
        })
        .then_idle(6)
        .then_execute(move |test| async move {
            let lit = FurnaceLikeProperties::from_state_id(test.block_state_id(&furnace).await).lit;
            test.assert_true(
                lit,
                "Expected furnace fed by top (input) and side (fuel) hoppers to ignite",
            )
        })
        .then_succeed();
    Ok(())
}

/// What `set-slot-rule` of the plugin interface does.
fn set_slot_rule(
    test: &GameTestContext,
    container: &BlockPos,
    slot: usize,
    insert: SlotAccess,
    extract: SlotAccess,
) -> GameTestResult<()> {
    let missing = || GameTestError::World("The container has no place for rules".to_string());
    let entity = server_world(test)?
        .get_block_entity(&test.absolute_pos(container))
        .ok_or_else(missing)?;
    let inventory = entity.clone().get_inventory().ok_or_else(missing)?;
    let (rules, slot) = inventory.slot_rules(slot).ok_or_else(missing)?;
    rules.set(slot, Some(SlotRule { insert, extract }));
    entity.changes().ok_or_else(missing)?.mark_unsaved();
    Ok(())
}

fn only(faces: Faces, item: &str) -> SlotAccess {
    SlotAccess {
        faces,
        items: Some([item.to_string()].into()),
    }
}

const TOP: Faces = Faces::NONE.with(BlockDirection::Up);
const BOTTOM: Faces = Faces::NONE.with(BlockDirection::Down);
const CLOSED: SlotAccess = SlotAccess {
    faces: Faces::NONE,
    items: None,
};

/// The other way round than usual: ore and fuel come from above, and nothing from the side. Only
/// gold goes out at the bottom.
pub async fn test_hoppers_follow_the_rules_of_a_furnace(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 5, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let furnace = BlockPos::new(2, 2, 1);
    let (above, beside, below) = (
        BlockPos::new(2, 3, 1),
        BlockPos::new(1, 2, 1),
        BlockPos::new(2, 1, 1),
    );
    test.set_block_default(&furnace, &Block::FURNACE).await?;
    set_slot_rule(&test, &furnace, 0, only(TOP, "minecraft:raw_iron"), CLOSED)?;
    set_slot_rule(&test, &furnace, 1, only(TOP, "#minecraft:coals"), CLOSED)?;
    set_slot_rule(
        &test,
        &furnace,
        2,
        CLOSED,
        only(BOTTOM, "minecraft:gold_ingot"),
    )?;
    test.set_container_item(&furnace, 2, "minecraft:iron_ingot", 1)
        .await?;
    for (hopper, facing) in [
        (above, FacingHopper::Down),
        (beside, FacingHopper::East),
        (below, FacingHopper::Down),
    ] {
        test.set_block(&hopper, hopper_state(facing, true)).await?;
    }
    test.set_container_item(&beside, 0, "minecraft:coal", 1)
        .await?;
    for (slot, item) in ["minecraft:dirt", "minecraft:charcoal", "minecraft:raw_iron"]
        .into_iter()
        .enumerate()
    {
        test.set_container_item(&above, slot, item, 1).await?;
    }

    test.start_sequence()
        .then_idle(30)
        .then_execute(move |test| async move {
            let lit = FurnaceLikeProperties::from_state_id(test.block_state_id(&furnace).await).lit;
            test.assert_true(lit, "Expected both ore and fuel to come from above")?;
            test.assert_container_contains_count(&above, "minecraft:dirt", 1)
                .await?;
            test.assert_container_contains_count(&beside, "minecraft:coal", 1)
                .await?;
            test.assert_container_empty(&below).await?;
            // The hopper waits by now and has to notice that something else is there.
            test.set_container_item(&furnace, 2, "minecraft:gold_ingot", 1)
                .await
        })
        .then_idle(10)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&below, "minecraft:gold_ingot", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

/// A hopper with rules of its own is a filter, both for a chest above it and for items on it.
pub async fn test_hopper_with_rules_filters_items(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(4, 5, 4).await?;
    test.build_floor(4, 4, &Block::STONE).await?;
    let (barrel, hopper, chest) = (
        BlockPos::new(1, 1, 1),
        BlockPos::new(1, 2, 1),
        BlockPos::new(1, 3, 1),
    );
    test.set_block_default(&barrel, &Block::BARREL).await?;
    test.set_block(&hopper, hopper_state(FacingHopper::Down, true))
        .await?;
    let coal = || only(TOP, "minecraft:coal");
    // The first slot keeps what it has.
    set_slot_rule(&test, &hopper, 0, coal(), CLOSED)?;
    for slot in 1..5 {
        set_slot_rule(&test, &hopper, slot, coal(), only(BOTTOM, "minecraft:coal"))?;
    }
    test.set_container_item(&hopper, 0, "minecraft:stick", 1)
        .await?;
    test.set_block_default(&chest, &Block::CHEST).await?;
    test.set_container_item(&chest, 0, "minecraft:dirt", 2)
        .await?;
    test.set_container_item(&chest, 1, "minecraft:coal", 2)
        .await?;

    test.start_sequence()
        .then_idle(30)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&barrel, "minecraft:coal", 2)
                .await?;
            test.assert_container_contains_count(&hopper, "minecraft:stick", 1)
                .await?;
            test.assert_container_contains_count(&chest, "minecraft:dirt", 2)
                .await?;
            test.set_block_default(&chest, &Block::AIR).await?;
            for item in ["minecraft:coal", "minecraft:emerald"] {
                test.spawn_item_at(item, 1, Vector3::new(1.5, 3.2, 1.5))
                    .await?;
            }
            Ok(())
        })
        .then_idle(30)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&barrel, "minecraft:coal", 3)
                .await?;
            test.assert_container_contains_count(&barrel, "minecraft:emerald", 0)
                .await
        })
        .then_succeed();
    Ok(())
}

/// Droppers and dispensers only let go of what the rules of their own slots allow.
pub async fn test_droppers_keep_what_their_rules_hold(test: GameTestContext) -> GameTestResult<()> {
    const SLOTS: usize = 9;
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;
    let (dropper, barrel) = (BlockPos::new(1, 1, 1), BlockPos::new(1, 2, 1));
    let dispenser = BlockPos::new(1, 1, 3);
    for (pos, block) in [(dropper, &Block::DROPPER), (dispenser, &Block::DISPENSER)] {
        let mut props = DispenserLikeProperties::default(block);
        props.facing = Facing::Up;
        test.set_block(&pos, props.to_state_id(block)).await?;
        for slot in 0..SLOTS {
            set_slot_rule(&test, &pos, slot, CLOSED, CLOSED)?;
            test.set_container_item(&pos, slot, "minecraft:diamond", 1)
                .await?;
        }
    }
    test.set_block_default(&barrel, &Block::BARREL).await?;
    let up = SlotAccess {
        faces: TOP,
        items: None,
    };
    set_slot_rule(&test, &dropper, SLOTS - 1, CLOSED, up)?;
    test.set_container_item(&dropper, SLOTS - 1, "minecraft:coal", 1)
        .await?;
    for pos in [dropper, dispenser] {
        test.set_block_default(&pos.offset(Vector3::new(1, 0, 0)), &Block::REDSTONE_BLOCK)
            .await?;
    }

    test.start_sequence()
        .then_idle(10)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&barrel, "minecraft:coal", 1)
                .await?;
            for (pos, diamonds) in [(barrel, 0), (dropper, 8), (dispenser, 9)] {
                test.assert_container_contains_count(&pos, "minecraft:diamond", diamonds)
                    .await?;
            }
            Ok(())
        })
        .then_succeed();
    Ok(())
}

/// Each half of a double chest has its own rules.
pub async fn test_hopper_follows_the_rules_of_a_double_chest(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(6, 5, 5).await?;
    test.build_floor(6, 5, &Block::STONE).await?;
    let halves = [
        (BlockPos::new(2, 1, 3), ChestType::Left),
        (BlockPos::new(3, 1, 3), ChestType::Right),
    ];
    for (pos, r#type) in halves {
        let half = chest_half(&test, &Block::CHEST, r#type).await?;
        test.set_block(&pos, half).await?;
    }
    let [(left, _), (right, _)] = halves;
    // Hoppers fill the right half first.
    for slot in 0..27 {
        set_slot_rule(&test, &right, slot, CLOSED, CLOSED)?;
    }
    let hopper = BlockPos::new(3, 2, 3);
    test.set_block(&hopper, hopper_state(FacingHopper::Down, true))
        .await?;
    test.set_container_item(&hopper, 0, "minecraft:coal", 1)
        .await?;

    test.start_sequence()
        .then_idle(10)
        .then_execute(move |test| async move {
            test.assert_container_empty(&hopper).await?;
            test.assert_container_contains_count(&left, "minecraft:coal", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_blast_furnace_smelts_raw_iron(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(4, 4, 4).await?;
    test.build_floor(3, 3, &Block::STONE).await?;
    let bf = BlockPos::new(1, 1, 1);
    test.set_block_default(&bf, &Block::BLAST_FURNACE).await?;
    test.set_container_item(&bf, 0, "minecraft:raw_iron", 1)
        .await?;
    test.set_container_item(&bf, 1, "minecraft:coal", 1).await?;

    test.start_sequence()
        .then_idle(2)
        .then_execute(move |test| async move {
            let lit = FurnaceLikeProperties::from_state_id(test.block_state_id(&bf).await).lit;
            test.assert_true(
                lit,
                "Expected blast_furnace to ignite with raw_iron and coal",
            )
        })
        .then_succeed();
    Ok(())
}

pub async fn test_smoker_cooks_raw_beef(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(4, 4, 4).await?;
    test.build_floor(3, 3, &Block::STONE).await?;
    let smoker = BlockPos::new(1, 1, 1);
    test.set_block_default(&smoker, &Block::SMOKER).await?;
    test.set_container_item(&smoker, 0, "minecraft:beef", 1)
        .await?;
    test.set_container_item(&smoker, 1, "minecraft:coal", 1)
        .await?;

    test.start_sequence()
        .then_idle(2)
        .then_execute(move |test| async move {
            let lit = FurnaceLikeProperties::from_state_id(test.block_state_id(&smoker).await).lit;
            test.assert_true(lit, "Expected smoker to ignite with raw beef and coal")
        })
        .then_succeed();
    Ok(())
}

pub async fn test_crafter_crafts_iron_ingot_from_nuggets(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let crafter = BlockPos::new(1, 1, 1);
    let chest = BlockPos::new(2, 1, 1);
    let mut props = CrafterLikeProperties::default(&Block::CRAFTER);
    props.orientation = Orientation::EastUp;
    let crafter_state = rotated(&test, props.to_state_id(&Block::CRAFTER)).await?;
    test.set_block(&crafter, crafter_state).await?;
    test.set_block_default(&chest, &Block::CHEST).await?;

    for slot in 0..9 {
        test.set_container_item(&crafter, slot, "minecraft:iron_nugget", 1)
            .await?;
    }
    test.set_block_default(&BlockPos::new(1, 2, 1), &Block::REDSTONE_BLOCK)
        .await?;

    test.start_sequence()
        .then_idle(6)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&chest, "minecraft:iron_ingot", 1)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_crafter_disabled_slots_skip_items(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let crafter = BlockPos::new(1, 1, 1);
    let chest = BlockPos::new(2, 1, 1);
    let mut props = CrafterLikeProperties::default(&Block::CRAFTER);
    props.orientation = Orientation::EastUp;
    let crafter_state = rotated(&test, props.to_state_id(&Block::CRAFTER)).await?;
    test.set_block(&crafter, crafter_state).await?;
    test.set_block_default(&chest, &Block::CHEST).await?;

    // Two planks vertically craft 4 sticks
    test.set_container_item(&crafter, 0, "minecraft:oak_planks", 1)
        .await?;
    test.set_container_item(&crafter, 3, "minecraft:oak_planks", 1)
        .await?;
    test.set_block_default(&BlockPos::new(1, 2, 1), &Block::REDSTONE_BLOCK)
        .await?;

    test.start_sequence()
        .then_idle(6)
        .then_execute(move |test| async move {
            test.assert_container_contains_count(&chest, "minecraft:stick", 4)
                .await
        })
        .then_succeed();
    Ok(())
}

pub async fn test_barrel_and_trapped_chest_inventories(
    test: GameTestContext,
) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 4, &Block::STONE).await?;
    let barrel = BlockPos::new(1, 1, 1);
    let trapped = BlockPos::new(3, 1, 1);
    test.set_block_default(&barrel, &Block::BARREL).await?;
    test.set_block_default(&trapped, &Block::TRAPPED_CHEST)
        .await?;

    test.set_container_item(&barrel, 0, "minecraft:diamond", 4)
        .await?;
    test.set_container_item(&trapped, 0, "minecraft:emerald", 6)
        .await?;

    test.assert_container_contains_count(&barrel, "minecraft:diamond", 4)
        .await?;
    test.assert_container_contains_count(&trapped, "minecraft:emerald", 6)
        .await?;
    test.succeed();
    Ok(())
}

pub async fn test_block_entity_replacement(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(3, 3, 3).await?;
    let pos = BlockPos::new(1, 1, 1);
    test.set_block_default(&pos, &Block::RED_SHULKER_BOX)
        .await?;
    test.set_container_item(&pos, 0, "minecraft:diamond", 5)
        .await?;
    test.set_block_default(&pos, &Block::BLUE_SHULKER_BOX)
        .await?;
    test.assert_container_empty(&pos).await?;

    test.set_block_default(&pos, &Block::COPPER_CHEST).await?;
    test.set_container_item(&pos, 0, "minecraft:diamond", 5)
        .await?;
    test.set_block_default(&pos, &Block::EXPOSED_COPPER_CHEST)
        .await?;
    test.assert_container_contains_count(&pos, "minecraft:diamond", 5)
        .await?;

    let mut statue = NbtCompound::new();
    statue.put_string("id", "minecraft:copper_golem_statue".to_string());
    statue.put_string("custom_name", "Copper".to_string());
    test.set_block_with_nbt(&pos, Block::COPPER_GOLEM_STATUE.default_state.id, &statue)
        .await?;
    test.set_block_default(&pos, &Block::WAXED_COPPER_GOLEM_STATUE)
        .await?;
    if test
        .block_entity_nbt(&pos)
        .await?
        .as_ref()
        .and_then(|nbt| nbt.get_compound("components"))
        .and_then(|components| components.get("minecraft:custom_name"))
        .is_none()
    {
        return Err(test.fail_at(&pos, "Waxing removed the statue name"));
    }
    test.succeed();
    Ok(())
}

/// Both halves of a trapped double chest give a signal as soon as somebody opens it.
pub async fn test_trapped_double_chest_reacts_at_once(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(6, 4, 5).await?;
    test.build_floor(6, 5, &Block::STONE).await?;
    let halves = [
        (BlockPos::new(2, 1, 3), ChestType::Left),
        (BlockPos::new(3, 1, 3), ChestType::Right),
    ];
    for (pos, r#type) in halves {
        let half = chest_half(&test, &Block::TRAPPED_CHEST, r#type).await?;
        test.set_block(&pos, half).await?;
    }
    let wires = [BlockPos::new(1, 1, 3), BlockPos::new(4, 1, 3)];
    for wire in &wires {
        test.set_block_default(wire, &Block::REDSTONE_WIRE).await?;
    }

    let player = test
        .spawn_simulated_player(
            "ChestTester",
            Vector3::new(2.5, 1.0, 1.5),
            GameMode::Survival,
        )
        .await?;
    let real_player = server_world(&test)?
        .get_player_by_id(player.entity_id())
        .ok_or_else(|| GameTestError::World("Simulated player was not spawned".to_string()))?;
    player.use_block(&test.absolute_pos(&halves[0].0), Hand::Right)?;
    for wire in &wires {
        let power =
            RedstoneWireLikeProperties::from_state_id(test.block_state_id(wire).await).power;
        test.assert_true(
            power == 1,
            format!("Expected power 1 when opened, got {power}"),
        )?;
    }
    real_player.close_handled_screen();
    for wire in &wires {
        let power =
            RedstoneWireLikeProperties::from_state_id(test.block_state_id(wire).await).power;
        test.assert_true(
            power == 0,
            format!("Expected no power when closed, got {power}"),
        )?;
    }
    test.succeed();
    Ok(())
}

/// Half of a double chest that faces the north side of the test.
async fn chest_half(
    test: &GameTestContext,
    block: &Block,
    r#type: ChestType,
) -> GameTestResult<BlockStateId> {
    let mut props = ChestLikeProperties::default(block);
    props.facing = HorizontalFacing::North;
    props.r#type = r#type;
    test.world()
        .rotate_block_state(props.to_state_id(block), test.placement().rotation())
        .await
}

/// Vanilla `ChestBlock.MENU_PROVIDER_COMBINER`: a lock on one half keeps the whole chest shut, and
/// its loot stays packed.
pub async fn test_locked_half_locks_a_double_chest(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;

    let packed_half = BlockPos::new(2, 1, 3);
    let mut loot = NbtCompound::new();
    loot.put_string("id", "minecraft:chest".to_string());
    loot.put_string("LootTable", "minecraft:chests/simple_dungeon".to_string());
    let left = chest_half(&test, &Block::CHEST, ChestType::Left).await?;
    test.set_block_with_nbt(&packed_half, left, &loot).await?;

    let mut key = NbtCompound::new();
    key.put_string("items", "minecraft:stick".to_string());
    let mut locked = NbtCompound::new();
    locked.put_string("id", "minecraft:chest".to_string());
    locked.put_compound("lock", key);
    let right = chest_half(&test, &Block::CHEST, ChestType::Right).await?;
    test.set_block_with_nbt(&BlockPos::new(3, 1, 3), right, &locked)
        .await?;

    let player = test
        .spawn_simulated_player(
            "LockTester",
            Vector3::new(2.5, 1.0, 1.5),
            GameMode::Survival,
        )
        .await?;
    let real_player = server_world(&test)?
        .get_player_by_id(player.entity_id())
        .ok_or_else(|| GameTestError::World("Simulated player was not spawned".to_string()))?;
    player.use_block(&test.absolute_pos(&packed_half), Hand::Right)?;
    test.assert_true(
        !real_player.has_open_container(),
        "Expected the locked half to keep the chest shut",
    )?;
    let nbt = test.block_entity_nbt(&packed_half).await?;
    test.assert_true(
        nbt.is_some_and(|nbt| nbt.get_string("LootTable").is_some()),
        "Expected the loot to stay packed",
    )?;
    test.succeed();
    Ok(())
}
