use crate::test_support::{java_sound_recipient, server};
use puffkin_core::entity::ai::brain::memory::{NearestVisibleLivingEntities, types};
use puffkin_core::entity::mob::piglin::PiglinEntity;
use puffkin_core::entity::mob::piglin_ai::PiglinAi;
use puffkin_core::entity::{Entity, EntityBase};
use puffkin_core::plugin::api::events::EventPriority;
use puffkin_core::plugin::{BoxFuture, EventRwHandler};
use puffkin_core::server::Server;
use puffkin_core::world::World;
use puffkin_data::dimension::Dimension;
use puffkin_data::entity::EntityType;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use std::sync::Arc;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn spawn_piglin(world: &Arc<World>, x: f64) -> Result<Arc<PiglinEntity>, &'static str> {
    let piglin = PiglinEntity::new(Entity::new(
        world.clone(),
        Vector3::new(x, 64.0, 0.5),
        &EntityType::PIGLIN,
    ));
    piglin.mob_entity.with_brain(piglin.as_ref(), |_| {});
    if !world.spawn_entity(piglin.clone()) {
        return Err("Failed to spawn piglin");
    }
    Ok(piglin)
}

struct CancelInventoryOpen {
    cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl
    EventRwHandler<puffkin_core::plugin::api::events::inventory::inventory_open::InventoryOpenEvent>
    for CancelInventoryOpen
{
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut puffkin_core::plugin::api::events::inventory::inventory_open::InventoryOpenEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if self.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                event.cancelled = true;
            }
        })
    }
}

fn place_guarded_containers(world: &Arc<World>) -> [BlockPos; 4] {
    use puffkin_core::block::entities::{
        BlockEntity, barrel::BarrelBlockEntity, chest::ChestBlockEntity,
        shulker_box::ShulkerBoxBlockEntity,
    };
    use puffkin_data::Block;
    use puffkin_nbt::compound::NbtCompound;
    use puffkin_world::world::BlockFlags;

    let barrel_pos = BlockPos::new(0, 64, 0);
    let ender_pos = BlockPos::new(1, 64, 0);
    let shulker_pos = BlockPos::new(2, 64, 0);
    let chest_pos = BlockPos::new(3, 64, 0);
    world.set_block_state(
        &barrel_pos,
        Block::BARREL.default_state.id,
        BlockFlags::empty(),
    );
    world.add_block_entity(Arc::new(BarrelBlockEntity::from_nbt(
        &NbtCompound::new(),
        barrel_pos,
    )));
    world.set_block_state(
        &ender_pos,
        Block::ENDER_CHEST.default_state.id,
        BlockFlags::empty(),
    );
    world.set_block_state(
        &shulker_pos,
        Block::SHULKER_BOX.default_state.id,
        BlockFlags::empty(),
    );
    world.add_block_entity(Arc::new(ShulkerBoxBlockEntity::from_nbt(
        &NbtCompound::new(),
        shulker_pos,
    )));
    world.set_block_state(
        &chest_pos,
        Block::CHEST.default_state.id,
        BlockFlags::empty(),
    );
    world.add_block_entity(Arc::new(ChestBlockEntity::from_nbt(
        &NbtCompound::new(),
        chest_pos,
    )));
    [barrel_pos, ender_pos, shulker_pos, chest_pos]
}

struct GuardedContainerCase {
    behavior: &'static dyn puffkin_core::block::BlockBehaviour,
    block: &'static puffkin_data::Block,
    pos: BlockPos,
    stat: puffkin_data::statistic::CustomStatistic,
    label: &'static str,
}

fn guarded_container_cases(positions: [BlockPos; 4]) -> [GuardedContainerCase; 4] {
    use puffkin_blocks::{
        barrel::BarrelBlock, chests::ChestBlock, ender_chest::EnderChestBlock,
        shulker_box::ShulkerBoxBlock,
    };
    use puffkin_core::block::BlockBehaviour;
    use puffkin_data::{Block, statistic::CustomStatistic};

    let [barrel_pos, ender_pos, shulker_pos, chest_pos] = positions;
    [
        GuardedContainerCase {
            behavior: &BarrelBlock as &dyn BlockBehaviour,
            block: &Block::BARREL,
            pos: barrel_pos,
            stat: CustomStatistic::OpenBarrel,
            label: "barrel",
        },
        GuardedContainerCase {
            behavior: &EnderChestBlock as &dyn BlockBehaviour,
            block: &Block::ENDER_CHEST,
            pos: ender_pos,
            stat: CustomStatistic::OpenEnderchest,
            label: "ender chest",
        },
        GuardedContainerCase {
            behavior: &ShulkerBoxBlock as &dyn BlockBehaviour,
            block: &Block::SHULKER_BOX,
            pos: shulker_pos,
            stat: CustomStatistic::OpenShulkerBox,
            label: "shulker box",
        },
        GuardedContainerCase {
            behavior: &ChestBlock as &dyn BlockBehaviour,
            block: &Block::CHEST,
            pos: chest_pos,
            stat: CustomStatistic::OpenChest,
            label: "chest",
        },
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_inventory_open_does_not_award_stat_or_anger_piglins() -> TestResult {
    use puffkin_core::block::{BlockBehaviour, BlockHitResult, NormalUseArgs};
    use puffkin_data::{Block, BlockDirection};
    use puffkin_util::math::vector2::Vector2;
    use puffkin_world::chunk::ChunkData;
    use std::sync::atomic::{AtomicBool, Ordering};

    let folder = tempfile::tempdir()?;
    let srv = server(&folder).await?;
    let world = srv.get_world_from_dimension(&Dimension::THE_NETHER);
    world
        .level
        .loaded_chunks
        .insert(Vector2::new(0, 0), ChunkData::empty_sync(0, 0));

    let piglin = spawn_piglin(&world, 1.5)?;
    let (player, _stream) = java_sound_recipient(&srv, &world, "ContainerOpener")?;
    player.get_entity().pos.store(Vector3::new(0.5, 64.0, 0.5));
    player.get_entity().refresh_dimensions();
    let player_base: Arc<dyn EntityBase> = player.clone();
    piglin.mob_entity.with_brain(piglin.as_ref(), |brain| {
        brain.set(
            types::NEAREST_VISIBLE_LIVING_ENTITIES,
            NearestVisibleLivingEntities::new(vec![player_base]),
        );
    });
    PiglinAi::update_activity(&piglin);

    let containers = guarded_container_cases(place_guarded_containers(&world));

    let cancel = Arc::new(AtomicBool::new(true));
    srv.plugin_manager.register_blocking(
        Arc::new(CancelInventoryOpen {
            cancel: Arc::clone(&cancel),
        }),
        EventPriority::Highest,
        None,
    );

    let cursor = Vector3::new(0.5, 0.5, 1.0);
    let hit = BlockHitResult {
        face: &BlockDirection::South,
        cursor_pos: &cursor,
    };
    let use_block = |behavior: &dyn BlockBehaviour, block: &'static Block, pos: &BlockPos| {
        behavior.normal_use(NormalUseArgs {
            server: &srv,
            world: &world,
            block,
            position: pos,
            player: &player,
            hit: &hit,
        });
    };

    for case in &containers {
        use_block(case.behavior, case.block, &case.pos);
        assert_eq!(
            player.get_custom_stat(case.stat),
            0,
            "{} cancelled stat",
            case.label
        );
    }
    assert!(
        piglin
            .mob_entity
            .with_brain(piglin.as_ref(), |b| b.get(types::ANGRY_AT).is_none())
    );

    cancel.store(false, Ordering::Relaxed);
    let player_uuid = Some(player.get_entity().entity_uuid);
    for case in &containers {
        piglin.mob_entity.with_brain(piglin.as_ref(), |b| {
            b.erase(types::ANGRY_AT.id());
        });
        PiglinAi::update_activity(&piglin);
        use_block(case.behavior, case.block, &case.pos);
        assert_eq!(player.get_custom_stat(case.stat), 1, "{} stat", case.label);
        assert_eq!(
            piglin
                .mob_entity
                .with_brain(piglin.as_ref(), |b| b.get(types::ANGRY_AT).copied()),
            player_uuid,
            "{} anger",
            case.label
        );
    }

    srv.shutdown().await;
    Ok(())
}
