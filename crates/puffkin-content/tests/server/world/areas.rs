use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering::Relaxed;

use crate::test_support::{java_sound_recipient, server};
use puffkin_core::block::BlockHitResult;
use puffkin_core::entity::EntityBase;
use puffkin_core::world::areas::{Area, rule};
use puffkin_core::world::explosion::{BlockInteraction, Explosion};
use puffkin_data::block_properties::LeverLikeProperties;
use puffkin_data::damage::DamageType;
use puffkin_data::dimension::Dimension;
use puffkin_data::{Block, BlockDirection};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

/// The blocks from 0 to 7 of the chunk at 0, 0.
fn protected() -> Area {
    let rules = [rule::BREAK, rule::USE, rule::PVP, rule::DAMAGE, rule::MOBS];
    Area {
        owner: "test".to_owned(),
        name: "town".to_owned(),
        low: Vector3::new(0.0, 0.0, 0.0),
        high: Vector3::new(8.0, 100.0, 16.0),
        corners: Vec::new(),
        order: 0,
        rules: rules.map(|rule| (rule.to_owned(), false)).into(),
        members: BTreeSet::new(),
        permission: None,
        is_saved: false,
    }
}

const INSIDE: BlockPos = BlockPos::new(3, 64, 3);
const OUTSIDE: BlockPos = BlockPos::new(12, 64, 3);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_server_follows_the_rules_of_an_area() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let chunk = INSIDE.chunk_position();
    (world.level.loaded_chunks).insert(chunk, ChunkData::empty_sync(chunk.x, chunk.y));
    let (player, _peer) = java_sound_recipient(&server, &world, "player")?;
    player.set_client_loaded(true);
    let (other, _other_peer) = java_sound_recipient(&server, &world, "other")?;

    let set = |position: &BlockPos, block: &Block| {
        world.set_block_state(position, block.default_state.id, BlockFlags::NOTIFY_ALL);
    };
    let can_break = |position: &BlockPos| {
        set(position, &Block::GLASS);
        let broken = world.break_block(position, Some(&player), BlockFlags::SKIP_DROPS);
        assert_eq!(broken.is_some(), world.get_block_state(position).is_air());
        broken.is_some()
    };
    let can_use = |position: &BlockPos| {
        set(position, &Block::LEVER);
        let hit = BlockHitResult {
            face: &BlockDirection::Up,
            cursor_pos: &Vector3::new(0.5, 0.5, 0.5),
        };
        world
            .block_registry
            .on_use(&Block::LEVER, &player, position, &hit, &server, &world);
        let state = world.get_block_state_id(position);
        LeverLikeProperties::from_state_id(state).powered
    };
    let survives_explosion = |position: &BlockPos| {
        set(position, &Block::GLASS);
        Explosion::new(3.0, position.to_centered_f64(), BlockInteraction::Destroy).explode(&world);
        !world.get_block_state(position).is_air()
    };
    let can_be_hurt = |position: &BlockPos, source: Option<&dyn EntityBase>| {
        player.get_entity().set_pos(position.to_centered_f64());
        player.living_entity.hurt_cooldown.store(0, Relaxed);
        player.living_entity.set_health(20.0);
        player.damage_with_context(
            player.as_ref(),
            1.0,
            DamageType::GENERIC,
            None,
            source,
            source,
        )
    };

    for position in [&INSIDE, &OUTSIDE] {
        assert!(can_break(position) && can_use(position) && !survives_explosion(position));
        assert!(world.may_mob_appear(position));
    }
    assert!(can_be_hurt(&INSIDE, None));

    assert!(world.areas.is_empty());
    world.areas.set([protected()]);
    assert!(!can_break(&INSIDE) && !can_use(&INSIDE) && survives_explosion(&INSIDE));
    assert!(can_break(&OUTSIDE) && can_use(&OUTSIDE) && !survives_explosion(&OUTSIDE));
    assert!(!world.may_mob_appear(&INSIDE) && world.may_mob_appear(&OUTSIDE));
    assert!(!can_be_hurt(&INSIDE, None) && can_be_hurt(&OUTSIDE, None));

    // Nobody can shoot out of an area without pvp either
    let mut without_pvp = protected();
    without_pvp.rules = BTreeMap::from([(rule::PVP.to_owned(), false)]);
    world.areas.set([without_pvp]);
    other.get_entity().set_pos(INSIDE.to_centered_f64());
    assert!(can_be_hurt(&INSIDE, None) && !can_be_hurt(&INSIDE, Some(other.as_ref())));
    assert!(!can_be_hurt(&OUTSIDE, Some(other.as_ref())));
    other.get_entity().set_pos(OUTSIDE.to_centered_f64());
    assert!(can_be_hurt(&OUTSIDE, Some(other.as_ref())));

    let mut with_member = protected();
    with_member.members.insert(player.gameprofile.id);
    world.areas.set([with_member]);
    assert!(can_break(&INSIDE) && can_use(&INSIDE) && !can_be_hurt(&INSIDE, None));

    world.level.shutdown().await;
    Ok(())
}
