use std::sync::{Arc, atomic::Ordering};

use puffkin_data::{Block, entity::EntityType};
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support::world;
use puffkin_core::entity::ai::goal::{Goal, melee_attack::MeleeAttackGoal};
use puffkin_core::entity::mob::{Mob, TargetReason};
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::world::World;
use puffkin_mobs::{mob::zombie::ZombieEntityBase, passive::villager::VillagerEntity};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn set_block(world: &Arc<World>, pos: BlockPos, block: &Block) {
    world.set_block_state(
        &pos,
        block.default_state.id,
        BlockFlags::SKIP_BLOCK_ADDED_CALLBACK | BlockFlags::UPDATE_KNOWN_SHAPE,
    );
}

fn build_fence_deck(world: &Arc<World>) {
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));
    for x in 0..=8 {
        for z in 0..=8 {
            set_block(world, BlockPos::new(x, 63, z), &Block::SPRUCE_PLANKS);
        }
    }
    set_block(world, BlockPos::new(6, 64, 5), &Block::COBBLESTONE_WALL);
    set_block(world, BlockPos::new(5, 64, 6), &Block::OAK_FENCE);
}

fn spawn_zombie(world: &Arc<World>, pos: Vector3<f64>) -> Arc<ZombieEntityBase> {
    let zombie = ZombieEntityBase::new(Entity::new(world.clone(), pos, &EntityType::ZOMBIE));
    zombie
        .mob_entity
        .living_entity
        .entity
        .on_ground
        .store(true, Ordering::Relaxed);
    zombie
}

fn spawn_target(world: &Arc<World>, pos: Vector3<f64>) -> Arc<VillagerEntity> {
    let target = VillagerEntity::new(Entity::new(world.clone(), pos, &EntityType::VILLAGER));
    target
        .mob_entity
        .living_entity
        .entity
        .on_ground
        .store(true, Ordering::Relaxed);
    target
}

#[tokio::test]
async fn melee_attack_paths_into_target_block_against_fence_corner() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    build_fence_deck(&world);
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = 40;

    // Zombie stands at the near edge of (4, 64, 5), out of melee reach of a target
    // pressed against the wall/fence corner at the far edge of (5, 64, 5).
    let zombie = spawn_zombie(&world, Vector3::new(4.06, 64.0, 5.5));
    let target = spawn_target(&world, Vector3::new(5.8, 64.0, 5.5));
    zombie.set_mob_target(Some(target.clone()), TargetReason::ClosestEntity);

    let mut goal = MeleeAttackGoal::new(1.0, false);
    assert!(goal.can_start(zombie.as_ref()));
    goal.start(zombie.as_ref());
    goal.tick(zombie.as_ref());

    let path_end = zombie
        .mob_entity
        .steered()
        .navigator()
        .get_path()
        .and_then(|path| path.get_end_node().map(|node| node.pos));
    assert_eq!(
        path_end,
        Some(BlockPos::new(5, 64, 5)),
        "melee path must reach the target block (reach_range = 0), not stop one block short"
    );

    let living = &zombie.mob_entity.living_entity;
    let next = zombie.mob_entity.steered().navigator().tick(living);
    assert!(
        next.is_some(),
        "zombie should keep walking into the target block instead of finishing at (4.06, 64, 5.5)"
    );
    assert!(goal.should_continue(zombie.as_ref()));
    drop(target);

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn melee_attack_can_start_requires_path_or_attack_range() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    build_fence_deck(&world);
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = 40;

    let zombie = spawn_zombie(&world, Vector3::new(2.5, 64.0, 5.5));
    // Mid-air ground mob cannot compute a path.
    zombie
        .mob_entity
        .living_entity
        .entity
        .on_ground
        .store(false, Ordering::Relaxed);
    let far_target = spawn_target(&world, Vector3::new(6.5, 64.0, 5.5));
    zombie.set_mob_target(Some(far_target.clone()), TargetReason::ClosestEntity);

    let mut goal = MeleeAttackGoal::new(1.0, false);
    assert!(
        !goal.can_start(zombie.as_ref()),
        "must not start when no path can be created and target is out of melee range"
    );

    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = 60;
    let close_target = spawn_target(&world, Vector3::new(3.2, 64.0, 5.5));
    zombie.set_mob_target(Some(close_target.clone()), TargetReason::ClosestEntity);
    assert!(
        goal.can_start(zombie.as_ref()),
        "must still start without a path when target is already in melee attack range"
    );
    drop((far_target, close_target));

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn melee_attack_backs_off_fifteen_ticks_when_repath_fails() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    build_fence_deck(&world);
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = 40;

    let zombie = spawn_zombie(&world, Vector3::new(2.5, 64.0, 5.5));
    let target = spawn_target(&world, Vector3::new(5.5, 64.0, 5.5));
    zombie.set_mob_target(Some(target.clone()), TargetReason::ClosestEntity);

    let mut goal = MeleeAttackGoal::new(1.0, true);
    assert!(goal.can_start(zombie.as_ref()));
    goal.start(zombie.as_ref());

    // Force create_path to return None during tick repathing.
    zombie
        .mob_entity
        .living_entity
        .entity
        .on_ground
        .store(false, Ordering::Relaxed);
    goal.tick(zombie.as_ref());

    zombie.mob_entity.steered().navigator().stop();

    // A path can be found again, and a target that moved is what makes the goal look for one.
    zombie
        .mob_entity
        .living_entity
        .entity
        .on_ground
        .store(true, Ordering::Relaxed);
    target.get_entity().pos.store(Vector3::new(6.5, 64.0, 4.5));
    let ticks_until_path = (1..=30).find(|_| {
        goal.tick(zombie.as_ref());
        !zombie.mob_entity.steered().navigator().is_done()
    });
    // The delay is 4 to 10 ticks, plus 15 after a failure. This goal runs every tick.
    assert!(
        ticks_until_path.is_some_and(|ticks| (19..=25).contains(&ticks)),
        "expected a path after 19 to 25 ticks, got {ticks_until_path:?}"
    );
    drop(target);

    world.level.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn melee_attack_recomputes_stale_cached_path_on_start() -> TestResult {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    build_fence_deck(&world);
    world
        .level_time
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .world_age = 40;

    let zombie = spawn_zombie(&world, Vector3::new(2.5, 64.0, 5.5));
    let target = spawn_target(&world, Vector3::new(5.5, 64.0, 5.5));
    zombie.set_mob_target(Some(target.clone()), TargetReason::ClosestEntity);

    let mut goal = MeleeAttackGoal::new(1.0, false);
    assert!(goal.can_start(zombie.as_ref()));

    // Block the direct corridor after `can_start` and bump navigation_change_sequence as
    // a world block change does before `start` installs the cached path.
    set_block(&world, BlockPos::new(4, 64, 5), &Block::STONE);
    set_block(&world, BlockPos::new(4, 65, 5), &Block::STONE);
    world
        .navigation_change_sequence
        .fetch_add(1, Ordering::AcqRel);

    goal.start(zombie.as_ref());
    let crosses_wall = zombie
        .mob_entity
        .steered()
        .navigator()
        .get_path()
        .is_some_and(|path| {
            path.get_nodes()
                .iter()
                .any(|node| node.pos == BlockPos::new(4, 64, 5))
        });
    assert!(
        !crosses_wall,
        "start() must recompute cached path when blocks changed after can_start()"
    );
    drop(target);

    world.level.shutdown().await;
    Ok(())
}
