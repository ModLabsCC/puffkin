use std::collections::BTreeSet;
use std::sync::{
    Arc,
    atomic::{AtomicI32, AtomicUsize, Ordering},
};

use puffkin_core::block::BlockHitResult;
use puffkin_core::entity::{EntityBase, equipment_break_status};
use puffkin_core::plugin::{
    BoxFuture, EventRwHandler,
    api::events::{
        EventPriority,
        player::{
            player_item_break::PlayerItemBreakEvent, player_item_damage::PlayerItemDamageEvent,
        },
    },
};
use puffkin_core::server::Server;
use puffkin_data::{
    Block, BlockDirection, BlockId,
    data_component_impl::EquipmentSlot,
    dimension::Dimension,
    item::Item,
    item_stack::ItemStack,
    packet::{CURRENT_MC_VERSION, clientbound::play::ENTITY_EVENT},
    statistic::StatisticCategory,
};
use puffkin_inventory::{Inventory, player::player_inventory::PlayerInventory};
use puffkin_protocol::{
    codec::var_int::VarInt,
    java::{client::play::CKeepAlive, packet_decoder::TCPNetworkDecoder, server::play::SUseItemOn},
};
use puffkin_util::math::{position::BlockPos, vector3::Vector3};
use puffkin_world::{chunk::ChunkData, world::BlockFlags};

use crate::test_support;

const CURSOR: Vector3<f32> = Vector3::new(0.5, 1.0, 0.5);

/// Changes how much an item is damaged, or keeps it whole with 0.
#[derive(Default)]
struct Durability {
    damage: AtomicI32,
    damaged: AtomicUsize,
    broken: AtomicUsize,
}

impl EventRwHandler<PlayerItemDamageEvent> for Durability {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        event: &'a mut PlayerItemDamageEvent,
    ) -> BoxFuture<'a, ()> {
        self.damaged.fetch_add(1, Ordering::Relaxed);
        event.damage = self.damage.load(Ordering::Relaxed);
        event.cancelled = event.damage == 0;
        Box::pin(std::future::ready(()))
    }
}

impl EventRwHandler<PlayerItemBreakEvent> for Durability {
    fn handle<'a>(
        &'a self,
        _server: &'a Arc<Server>,
        _event: &'a mut PlayerItemBreakEvent,
    ) -> BoxFuture<'a, ()> {
        self.broken.fetch_add(1, Ordering::Relaxed);
        Box::pin(std::future::ready(()))
    }
}

impl Durability {
    fn install(server: &Server) -> Arc<Self> {
        let plugin = Arc::new(Self::default());
        let manager = &server.plugin_manager;
        manager.register_blocking::<PlayerItemDamageEvent, _>(
            plugin.clone(),
            EventPriority::Normal,
            None,
        );
        manager.register_blocking::<PlayerItemBreakEvent, _>(
            plugin.clone(),
            EventPriority::Normal,
            None,
        );
        plugin
    }
}

/// One tool of each kind on every block, so that a new use cannot forget the event.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugins_decide_how_much_a_use_on_a_block_damages() -> Result<(), Box<dyn std::error::Error>>
{
    const OTHER_MATERIALS: [&str; 6] = [
        "wooden_",
        "stone_",
        "copper_",
        "golden_",
        "diamond_",
        "netherite_",
    ];
    const DAMAGE: i32 = 3;
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, _peer) = test_support::java_sound_recipient(&server, &world, "Tools")?;
    let plugin = Durability::install(&server);
    let position = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(position.chunk_position(), ChunkData::empty_sync(0, 0));
    let tools = (0..Item::BUILT_IN_COUNT)
        .filter_map(Item::from_id)
        .filter(|item| {
            let name = item.registry_key;
            ItemStack::new(1, item).is_damageable()
                && !OTHER_MATERIALS.iter().any(|other| name.starts_with(other))
        });

    let mut damaged = BTreeSet::new();
    for tool in tools {
        for block in (0..BlockId::COUNT)
            .filter_map(BlockId::new)
            .map(Block::from_id)
        {
            for expected in [0, DAMAGE] {
                world.set_block_state(
                    &position.up(),
                    Block::AIR.default_state.id,
                    BlockFlags::empty(),
                );
                world.set_block_state(&position, block.default_state.id, BlockFlags::empty());
                let mut stack = ItemStack::new(1, tool);
                player.inventory().set_stack(0, stack.clone());
                plugin.damage.store(expected, Ordering::Relaxed);
                plugin.damaged.store(0, Ordering::Relaxed);

                let face = BlockDirection::Up;
                let hit = BlockHitResult {
                    face: &face,
                    cursor_pos: &CURSOR,
                };
                let result = server.block_registry.use_with_item(
                    block,
                    &player,
                    &position,
                    &hit,
                    &mut stack,
                    &EquipmentSlot::MAIN_HAND,
                    &server,
                    &world,
                );
                if !result.consumes_action() {
                    server
                        .item_registry
                        .use_on_block(&mut stack, &player, position, face, CURSOR, block, &server);
                }

                // Some uses change the slot themselves
                let in_slot = player.inventory().get_stack(0).get_damage();
                let damage = stack.get_damage().max(in_slot);
                let events = plugin.damaged.load(Ordering::Relaxed);
                let case = format!("{} on {}", tool.registry_key, block.name);
                assert!(events <= 1, "{case} asked plugins {events} times");
                let expected = if events == 0 { 0 } else { expected };
                assert_eq!(damage, expected, "{case} was damaged without the event");
                if events == 1 {
                    damaged.insert(tool.registry_key);
                } else {
                    break;
                }
            }
        }
    }
    let expected = [
        "flint_and_steel",
        "iron_axe",
        "iron_hoe",
        "iron_shovel",
        "shears",
    ];
    assert!(damaged.iter().eq(&expected), "damaged {damaged:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tool_that_breaks_on_a_block_breaks_once() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = test_support::server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    let (player, peer) = test_support::java_sound_recipient(&server, &world, "Breaker")?;
    let plugin = Durability::install(&server);
    plugin.damage.store(1, Ordering::Relaxed);
    let position = BlockPos::new(8, 64, 8);
    world
        .level
        .loaded_chunks
        .insert(position.chunk_position(), ChunkData::empty_sync(0, 0));
    player.set_client_loaded(true);
    player.teleport(Vector3::new(8.5, 65.0, 10.5), None, None, player.world());
    // Only entities that are tracked show a break
    let tracked: Arc<dyn EntityBase> = player.clone();
    world.entity_tracker.add_entity(&tracked, &world);
    let client = player.client.java().ok_or("missing Java client")?;
    let mut decoder = TCPNetworkDecoder::new(tokio::io::BufReader::new(peer));

    let uses = [
        (&Item::IRON_AXE, &Block::OAK_LOG),
        (&Item::IRON_AXE, &Block::COPPER_GOLEM_STATUE),
        (&Item::IRON_HOE, &Block::DIRT),
        (&Item::IRON_SHOVEL, &Block::GRASS_BLOCK),
        (&Item::FLINT_AND_STEEL, &Block::STONE),
        (&Item::FLINT_AND_STEEL, &Block::TNT),
        (&Item::SHEARS, &Block::WEEPING_VINES),
    ];
    let selected = usize::from(player.inventory().get_selected_slot());
    let hands = [
        (0, selected, EquipmentSlot::MAIN_HAND),
        (1, PlayerInventory::OFF_HAND_SLOT, EquipmentSlot::OFF_HAND),
    ];
    let mut marker = 0;
    for (tool, block) in uses {
        for (hand, slot, equipment_slot) in &hands {
            world.set_block_state(
                &position.up(),
                Block::AIR.default_state.id,
                BlockFlags::empty(),
            );
            world.set_block_state(&position, block.default_state.id, BlockFlags::empty());
            let mut stack = ItemStack::new(1, tool);
            stack.set_damage(stack.get_max_damage().ok_or("missing durability")? - 1);
            player.inventory().set_stack(*slot, stack);
            plugin.broken.store(0, Ordering::Relaxed);
            let statistic = || player.get_stat(StatisticCategory::Broken, i32::from(tool.id));
            let before = statistic();

            let packet = SUseItemOn {
                hand: VarInt(*hand),
                position,
                face: VarInt(BlockDirection::Up.to_index().into()),
                cursor_pos: CURSOR,
                inside_block: false,
                is_against_world_border: false,
                sequence: VarInt(1),
            };
            client.handle_use_item_on(&player, &packet, &server)?;

            marker += 1;
            assert!(client.try_send_packet(&CKeepAlive::new(marker)));
            let packets = test_support::read_java_packets_through_marker(
                &mut decoder,
                CURRENT_MC_VERSION,
                marker,
            )
            .await?;
            let mut status = player.entity_id().to_be_bytes().to_vec();
            status.push(equipment_break_status(equipment_slot) as u8);
            let shown = packets
                .iter()
                .filter(|packet| packet.id == ENTITY_EVENT.0 && packet.payload[..] == status)
                .count();
            let case = format!("{} on {}, hand {hand}", tool.registry_key, block.name);
            assert!(player.inventory().get_stack(*slot).is_empty(), "{case}");
            assert_eq!(plugin.broken.load(Ordering::Relaxed), 1, "{case}: event");
            assert_eq!(statistic() - before, 1, "{case}: statistic");
            assert_eq!(shown, 1, "{case}: break");
        }
    }
    Ok(())
}
