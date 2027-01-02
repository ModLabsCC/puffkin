use std::collections::HashMap;
use std::sync::Arc;

use puffkin_core::block::registry::BlockRegistry;
use puffkin_core::block::{BlockHitResult, RandomTickArgs, roll_loot};
use puffkin_core::world::{World, loot::LootContextParameters};
use puffkin_data::block_properties::{SlabProperties, SlabType};
use puffkin_data::custom_block::{self, Definition};
use puffkin_data::dimension::Dimension;
use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_data::tag::{self, Taggable};
use puffkin_data::{Block, BlockDirection, BlockId, BlockStateId};
use puffkin_util::math::boundingbox::BoundingBox;
use puffkin_util::math::{position::BlockPos, vector2::Vector2, vector3::Vector3};
use puffkin_world::chunk::ChunkData;
use puffkin_world::world::BlockFlags;

use crate::test_support::{java_sound_recipient, server, world};

/// Enough for water to flow.
const TICKS_PER_STEP: usize = 5;
/// Enough that every plant grows.
const RANDOM_TICKS: usize = 200;

/// A pack doesn't need a loot table for each block.
#[tokio::test]
async fn added_blocks_drop_themselves() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let world = world(&folder);
    let double_slab = {
        let mut slab = SlabProperties::default(&Block::OAK_SLAB);
        slab.r#type = SlabType::Double;
        slab.to_state_id(&Block::OAK_SLAB)
    };
    let iron_ore = Block::IRON_ORE.default_state.id;
    let glass = Block::GLASS.default_state.id;
    for (base, count, other) in [
        (double_slab, 2, None),
        (iron_ore, 0, Some((1, &Item::RAW_IRON))),
        (glass, 0, None),
    ] {
        let name = format!("drops:{}", base.to_block().name);
        let item = Item::from_id(base.to_block().item_id + 1).unwrap();
        let block = custom_block::add(&name, item, Definition::of(base.to_block()))?;
        let params = LootContextParameters {
            block_state: Some(block.own_state(base).to_state()),
            position: Some(Vector3::default()),
            tool: Some(ItemStack::new(1, &Item::IRON_PICKAXE)),
            ..Default::default()
        };
        let drops: Vec<_> = (roll_loot(&world, block, &params).iter())
            .map(|stack| (stack.item_count, stack.item))
            .collect();
        let own = (count > 0).then_some((count, item));
        assert_eq!(
            drops,
            own.into_iter().chain(other).collect::<Vec<_>>(),
            "{name}"
        );
    }
    Ok(())
}

/// The first and the last block of each behaviour.
fn blocks_of_all_behaviours(registry: &BlockRegistry) -> impl Iterator<Item = &'static Block> {
    let mut found = HashMap::new();
    for block in (0..).map_while(BlockId::new).map(Block::from_id) {
        // Eggs teleport to a place that is up to chance, and no pack adds the concrete here.
        if block.can_be_base()
            && block != &Block::DRAGON_EGG
            && !block.has_tag(&tag::Block::MINECRAFT_CONCRETE_POWDERS)
        {
            let name = registry.behaviour_name(block.id);
            let [_, last] = found.entry(name).or_insert([block, block]);
            *last = block;
        }
    }
    found.into_values().flatten()
}

/// Gives a block many random ticks.
fn grow(world: &Arc<World>, position: &BlockPos) {
    for _ in 0..RANDOM_TICKS {
        let (block, state_id) = world.get_block_and_state_id(position);
        if let Some(behaviour) = world.block_registry.get_puffkin_block(block.id) {
            behaviour.random_tick(RandomTickArgs {
                world,
                block,
                state_id,
                position,
            });
        }
    }
}

/// Two chunks that tick without chance.
fn prepare(world: &World) {
    let chunks = [Vector2::new(0, 0), Vector2::new(-1, -1)];
    for pos in chunks {
        let chunk = ChunkData::empty_sync(pos.x, pos.y);
        world.level.insert_loaded_chunk(pos, chunk);
    }
    *world.active_chunks.write().unwrap() = Arc::new(chunks.into_iter().collect());
    world.level_info.rcu(|info| {
        let mut info = info.as_ref().clone();
        info.game_rules.random_tick_speed = 0;
        // Items would press the pressure plates.
        info.game_rules.block_drops = false;
        info
    });
}

/// An added block runs the code of its base. Whatever happens to one of them has to happen to the
/// other as well, and the added block may not turn into its base.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn added_blocks_work_like_their_base() -> Result<(), Box<dyn std::error::Error>> {
    let folder = tempfile::tempdir()?;
    let server = server(&folder).await?;
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    prepare(&world);
    let (player, _stream) = java_sound_recipient(&server, &world, "Builder")?;
    let blocks = &world.block_registry;

    let [own_spot, base_spot, garden] = [(3, 3), (11, 11), (-8, -8)];
    let spots = [own_spot, base_spot, garden].map(|(x, z)| BlockPos::new(x, 64, z));
    let [own_spot, base_spot, garden] = spots;
    let around = |spot: BlockPos| {
        let side = || -2..=2;
        (-1..=3).flat_map(move |y| side().flat_map(move |x| side().map(move |z| spot.add(x, y, z))))
    };
    let clean = || {
        for (spot, pos) in spots
            .iter()
            .flat_map(|spot| around(*spot).map(move |pos| (spot, pos)))
        {
            let is_ground = pos.0.y < spot.0.y;
            let block = if is_ground { &Block::DIRT } else { &Block::AIR };
            let flags = BlockFlags::FORCE_STATE | BlockFlags::SKIP_DROPS;
            world.set_block_state(&pos, block.default_state.id, flags);
        }
        for spot in &spots {
            let area = BoundingBox::from_block(spot).expand_all(6.0);
            for entity in world.get_entities_at_box(&area) {
                world.remove_entity(entity.as_ref());
            }
        }
    };
    let tick = || (0..TICKS_PER_STEP).for_each(|_| world.tick_chunks());
    let set = |pos: &BlockPos, block: &Block| {
        world.set_block_state(pos, block.default_state.id, BlockFlags::NOTIFY_ALL);
    };
    let use_block = |pos: BlockPos| {
        let hit = BlockHitResult {
            face: &BlockDirection::South,
            cursor_pos: &Vector3::new(0.5, 0.5, 1.0),
        };
        let block = world.get_block(&pos);
        blocks.on_use(block, &player, &pos, &hit, &server, &world);
        player.close_handled_screen();
    };
    let steps: [(&str, &dyn Fn(BlockPos)); 7] = [
        ("placed", &|_| ()),
        ("used", &use_block),
        ("powered", &|pos| set(&pos.east(), &Block::REDSTONE_BLOCK)),
        ("unpowered", &|pos| set(&pos.east(), &Block::STONE)),
        ("below water", &|pos| set(&pos.up(), &Block::WATER)),
        ("without support", &|pos| set(&pos.down(), &Block::AIR)),
        ("broken", &|pos| {
            world.break_block(&pos, Some(&player), BlockFlags::NOTIFY_ALL);
        }),
    ];

    let mut differs = Vec::new();
    for base in blocks_of_all_behaviours(blocks) {
        let name = format!("like:{}", base.name);
        let own = custom_block::add(&name, &Item::PAPER, Definition::of(base))?;
        // The steps put some blocks of the game there, and trees have their own.
        let others = [
            &Block::DIRT,
            &Block::STONE,
            &Block::REDSTONE_BLOCK,
            &Block::MANGROVE_PROPAGULE,
        ];
        let became_base = |spot: BlockPos| {
            !others.contains(&base) && around(spot).any(|pos| world.get_block(&pos) == base)
        };
        'states: for offset in [0, base.states.len() - 1] {
            clean();
            // Until nothing flows any more.
            tick();
            clean();
            for (spot, block) in [(&own_spot, own), (&base_spot, base)] {
                world.set_block_state(spot, block.states[offset].id, BlockFlags::NOTIFY_ALL);
            }
            for (step, act) in &steps {
                act(own_spot);
                act(base_spot);
                tick();
                let [now, wanted] = [own_spot, base_spot].map(|spot| {
                    let states = around(spot).map(|pos| world.get_block_state_id(&pos).base());
                    states.collect::<Vec<BlockStateId>>()
                });
                if now != wanted || became_base(own_spot) {
                    differs.push(format!("{name} {offset} when {step}"));
                    break 'states;
                }
            }
        }
        set(&garden, own);
        grow(&world, &garden);
        if became_base(garden) {
            differs.push(format!("{name} when growing"));
        }
    }
    assert!(differs.is_empty(), "{}", differs.join("\n"));

    server.stop();
    server.shutdown().await;
    Ok(())
}
