use crate::test_support;
use puffkin_core::block::registry::BlockActionResult;
use puffkin_core::world::map::MapData;
use puffkin_data::data_component_impl::{CustomNameImpl, MapIdImpl};
use puffkin_data::dimension::Dimension;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::map_decoration::MapDecorationType;
use puffkin_data::{Block, BlockDirection};
use puffkin_protocol::codec::var_int::VarInt;
use puffkin_protocol::java::client::play::MapIcon;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use puffkin_world::world_info::data_files::MapFrameSaveData;

#[tokio::test]
async fn banner_marker_tracks_the_named_block_across_reload()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Mapper")?;
    let pos = BlockPos::new(3, 64, 5);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    world.set_block_state(
        &pos.down(),
        Block::STONE.default_state.id,
        BlockFlags::empty(),
    );
    world.set_block_state(
        &pos,
        Block::RED_BANNER.default_state.id,
        BlockFlags::empty(),
    );
    let banner = world.get_block_entity(&pos).ok_or("missing banner")?;
    let mut stack = ItemStack::new(1, &Item::RED_BANNER);
    let name = TextComponent::text("Home").bold();
    stack.set_data_component(CustomNameImpl { name: name.clone() });
    banner.apply_item_components(&stack);

    let id = server.next_map_id();
    let map = server
        .map_manager
        .create_map(id, Dimension::OVERWORLD.clone(), 0, 0, 1);
    let mut filled = ItemStack::new(1, &Item::FILLED_MAP);
    filled.set_data_component(MapIdImpl { id });
    let uses = || {
        player.get_stat(
            puffkin_data::statistic::StatisticCategory::Used,
            i32::from(Item::FILLED_MAP.id),
        )
    };
    let mut use_map = |location| {
        puffkin_core::item::record_item_use(&player, filled.item);
        server.item_registry.use_on_block(
            &mut filled,
            &player,
            location,
            BlockDirection::Up,
            Vector3::default(),
            &Block::RED_BANNER,
            &server,
        )
    };
    assert!(use_map(pos) == BlockActionResult::Success);
    assert_eq!(uses(), 1);
    assert!(use_map(pos.up()) == BlockActionResult::Fail);
    assert_eq!(uses(), 1);
    let saved = {
        let map = map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let icon = map.decoration_icons().next().ok_or("missing marker")?;
        assert_eq!(
            icon,
            MapIcon::new(
                VarInt(MapDecorationType::BANNER_RED.id as i32),
                4,
                6,
                8,
                Some(name)
            )
        );
        map.to_saved_data()
    };
    assert!(use_map(pos) == BlockActionResult::Success);
    assert!(
        map.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .decoration_icons()
            .next()
            .is_none()
    );
    let mut restored = MapData::from_saved_data(saved).ok_or("missing map")?;
    assert_eq!(restored.decoration_icons().count(), 1);
    banner.apply_item_components(&ItemStack::new(1, &Item::RED_BANNER));
    for _ in 0..16 {
        restored.update(&player);
    }
    assert!(restored.to_saved_data().banners.is_empty());
    assert!(restored.save_dirty);

    // The limit check is strict, and removing an existing marker is always allowed.
    for entity_id in 0..=256 {
        restored.track_frame(MapFrameSaveData {
            pos: [entity_id % 16, 64, entity_id / 16],
            rotation: 0,
            entity_id,
        });
    }
    assert!(!restored.toggle_banner(&world, pos, id));
    restored.remove_frame([0, 64, 16]);
    assert!(restored.toggle_banner(&world, pos, id));
    assert!(restored.toggle_banner(&world, pos, id));
    Ok(())
}
