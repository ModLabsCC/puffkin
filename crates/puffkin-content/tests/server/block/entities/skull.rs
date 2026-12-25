use crate::test_support;
use puffkin_core::block::entities::BlockEntity;
use puffkin_core::block::entities::skull::SkullBlockEntity;
use puffkin_core::entity::EntityBase;
use puffkin_data::Block;
use puffkin_data::data_component_impl::{CustomNameImpl, NoteBlockSoundImpl, ProfileImpl};
use puffkin_data::dimension::Dimension;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_protocol::java::server::play::SPickItemFromBlock;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::text::TextComponent;
use puffkin_util::{GameMode, PermissionLvl};
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;
use std::sync::Arc;

#[tokio::test]
async fn player_wall_head_keeps_components_across_reload_pick_and_drop()
-> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Skull")?;
    let pos = BlockPos::new(4, 64, 4);
    world
        .level
        .loaded_chunks
        .insert(pos.chunk_position(), ChunkData::empty_sync(0, 0));
    player.gamemode.store(GameMode::Creative);
    player.get_entity().set_pos(pos.add(0, 0, 2).to_f64());
    player.permission_lvl.store(PermissionLvl::Four);
    let support = pos.add(0, 0, -1);
    world.set_block_state(&support, Block::STONE.default_state.id, BlockFlags::empty());
    let mut stack = ItemStack::new(1, &Item::PLAYER_HEAD);
    stack.set_data_component(ProfileImpl {
        name: Some("Alex".into()),
        id: Some([1, -2, 3, -4]),
        model: Some("slim".into()),
        ..Default::default()
    });
    assert!(stack.get_hover_name().contains("Alex"));
    stack.set_data_component(NoteBlockSoundImpl {
        sound: "test:chime".into(),
    });
    stack.set_data_component(CustomNameImpl {
        name: TextComponent::text("Home").bold(),
    });
    assert_eq!(stack.translated_name(), TextComponent::text("Home").bold());
    let clicked = puffkin_core::block::BlockPlaceContext {
        clicked_pos: support,
        clicked_face: puffkin_data::BlockDirection::South,
        cursor_pos: Vector3::new(0.5, 0.5, 1.0),
        inside_block: false,
    };
    // Only the natural south-facing shape overlaps the player.
    let mut overridden = stack.clone();
    overridden.set_data_component(puffkin_data::data_component_impl::BlockStateImpl {
        properties: vec![("facing".into(), "north".into())].into(),
    });
    player.get_entity().set_pos(pos.to_f64());
    let blocked = server.block_registry.place_block(
        &player,
        &Block::PLAYER_HEAD,
        &server,
        &clicked,
        &overridden,
    );
    assert!(matches!(blocked, Ok(None)));
    player.get_entity().set_pos(pos.add(0, 0, 2).to_f64());
    let placed =
        server
            .block_registry
            .place_block(&player, &Block::PLAYER_HEAD, &server, &clicked, &stack);
    assert!(matches!(placed, Ok(Some(_))));
    assert_eq!(
        world.get_block_state_id(&pos).to_block(),
        &Block::PLAYER_WALL_HEAD
    );
    let skull = world.get_block_entity(&pos).ok_or("missing skull")?;
    let tag = skull.update_packet_nbt().ok_or("missing update")?;
    let loaded = Arc::new(SkullBlockEntity::from_nbt(&tag, pos));
    world.add_block_entity(loaded.clone());
    player
        .client
        .java()
        .ok_or("missing client")?
        .handle_pick_item_from_block(
            &player,
            &SPickItemFromBlock {
                pos,
                include_data: true,
            },
        );
    assert!(player.inventory().held_item().are_equal(&stack));
    let drops = world.get_block_drops(&pos, None, None);
    assert_eq!(drops.len(), 1);
    assert!(drops[0].are_equal(&stack));

    let mut mob = ItemStack::new(1, &Item::DRAGON_HEAD);
    loaded.collect_loot_components(&mut mob, None);
    assert_eq!(mob.get_custom_name(), stack.get_custom_name());
    assert!(mob.get_data_component::<ProfileImpl>().is_none());
    assert!(mob.get_data_component::<NoteBlockSoundImpl>().is_none());
    Ok(())
}
