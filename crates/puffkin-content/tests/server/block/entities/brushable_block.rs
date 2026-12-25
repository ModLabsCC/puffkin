use puffkin_core::block::entities::brushable_block::BrushableBlockBlockEntity;
use puffkin_data::block_properties::SuspiciousSandLikeProperties;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::{Block, BlockDirection, BlockId};
use puffkin_nbt::compound::NbtCompound;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_world::world::BlockFlags;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn brush_gravel_retracts_without_rerolling_loot() -> Result<(), Box<dyn std::error::Error>> {
    use crate::test_support;
    use puffkin_blocks::brushable_block::BrushableBlock;
    use puffkin_core::block::{BlockBehaviour, OnScheduledTickArgs};
    use puffkin_world::chunk::ChunkData;

    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&puffkin_data::dimension::Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Brusher")?;
    let pos = BlockPos::new(8, 65, 8);
    let block = &Block::SUSPICIOUS_GRAVEL;
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos.down(),
        Block::STONE.default_state.id,
        BlockFlags::NOTIFY_ALL,
    );
    world.set_block_state(&pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
    let mut tag = NbtCompound::new();
    tag.put_string("LootTable", "minecraft:archaeology/trail_ruins_rare".into());
    tag.put_long("LootTableSeed", 1);
    assert_eq!(world.load_block_entity_nbt(pos, &tag), Some(true));
    let entity = world.get_block_entity(&pos).ok_or("missing gravel")?;
    let gravel = entity
        .as_any()
        .downcast_ref::<BrushableBlockBlockEntity>()
        .ok_or("wrong entity")?;
    let set_time = |time| {
        world
            .level_time
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .load_from(0, time);
    };
    let brush = ItemStack::new(1, &Item::BRUSH);
    for tick in [0, 10, 20, 30, 40, 50, 60] {
        set_time(tick);
        assert!(!gravel.brush(&world, &player, BlockDirection::West, &brush));
    }
    let item = gravel.data().item.clone().ok_or("no loot")?;
    set_time(69);
    assert!(!gravel.brush(&world, &player, BlockDirection::East, &brush));
    for (tick, count, stage) in [
        (108, 7, 3),
        (110, 5, 2),
        (112, 5, 2),
        (114, 3, 2),
        (118, 1, 1),
        (122, 0, 0),
    ] {
        set_time(tick);
        BrushableBlock.on_scheduled_tick(OnScheduledTickArgs {
            world: &world,
            block,
            position: &pos,
            state_id: world.get_block_state_id(&pos),
        });
        let props = SuspiciousSandLikeProperties::from_state_id(world.get_block_state_id(&pos));
        let data = gravel.data();
        assert_eq!((data.count, props.dusted), (count, stage));
        assert_eq!(
            data.hit_direction,
            (count != 0).then_some(BlockDirection::West)
        );
    }
    for tick in (123..=213).step_by(10) {
        set_time(tick);
        assert_eq!(
            gravel.brush(&world, &player, BlockDirection::East, &brush),
            tick == 213
        );
    }
    assert_eq!(world.get_block(&pos).id, BlockId::GRAVEL);
    let drops = world.get_nearby_entities(Vector3::new(9.5, 65.625, 8.5), 0.1);
    let drop = drops
        .values()
        .next()
        .and_then(|drop| drop.get_item_entity())
        .ok_or("no item on east face")?;
    assert!(
        drop.get_item_stack()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .are_items_and_components_equal(&item)
    );
    Ok(())
}
