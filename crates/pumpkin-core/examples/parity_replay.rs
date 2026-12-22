//! Offline replay driver for tools/parity. Uses the same server tick as `GameTests`.
#[path = "parity_replay/entities.rs"]
mod entities;

use std::{env, error::Error, fs, path::Path, sync::Arc};

use pumpkin_config::{AdvancedConfiguration, BasicConfiguration, TelemetryConfig};
use pumpkin_core::{block::entities::BlockEntity, data::VanillaData, server::Server, world::World};
use pumpkin_data::{Block, dimension::Dimension, item::Item, item_stack::ItemStack};
use pumpkin_util::{
    math::{position::BlockPos, vector2::Vector2},
    world_seed::Seed,
};
use pumpkin_world::world::BlockFlags;
use serde::Deserialize;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Observation = (u16, i32);

#[derive(Deserialize)]
struct Action {
    tick: u32,
    pos: [i32; 3],
    block: Option<String>,
    stones: Option<u8>,
}

#[derive(Deserialize)]
struct Scenario {
    lane: u8,
    ticks: u32,
    actions: Vec<Action>,
    watch: Vec<[i32; 3]>,
}

impl Scenario {
    fn chunk(&self) -> Vector2<i32> {
        Vector2::new(i32::from(self.lane % 8), i32::from(self.lane / 8))
    }

    fn at(&self, [x, y, z]: [i32; 3]) -> BlockPos {
        let c = self.chunk();
        BlockPos::new(c.x * 16 + x, 270 + y, c.y * 16 + z)
    }

    fn apply(&self, world: &Arc<World>, tick: u32) -> Result<()> {
        for action in self.actions.iter().filter(|a| a.tick == tick) {
            let at = self.at(action.pos);
            if let Some(name) = &action.block {
                let block =
                    Block::from_name(name).ok_or_else(|| format!("unknown block {name}"))?;
                world.set_block_state(&at, block.default_state.id, BlockFlags::NOTIFY_ALL);
            }
            if let Some(n) = action.stones {
                let inv = world
                    .get_block_entity(&at)
                    .and_then(BlockEntity::get_inventory)
                    .ok_or_else(|| format!("no inventory at {at:?}"))?;
                inv.set_stack(0, ItemStack::new(n, &Item::STONE));
            }
        }
        Ok(())
    }

    fn observe(&self, world: &World) -> Vec<Observation> {
        self.watch
            .iter()
            .map(|pos| {
                let at = self.at(*pos);
                let id = world.get_block_state(&at).id.as_u16();
                let count = world
                    .get_block_entity(&at)
                    .and_then(BlockEntity::get_inventory)
                    .map_or(-1, |inv| {
                        (0..inv.size())
                            .map(|slot| i32::from(inv.get_stack(slot).item_count))
                            .sum()
                    });
                (id, count)
            })
            .collect()
    }
}

async fn replay(
    server: &Arc<Server>,
    scenarios: &[Scenario],
) -> Result<Vec<Vec<Vec<Observation>>>> {
    let world = server.get_world_from_dimension(&Dimension::OVERWORLD);
    {
        let mut forced = world
            .forced_chunks
            .lock()
            .map_err(|_| "poisoned chunk lock")?;
        let mut loading = world
            .level
            .chunk_loading
            .lock()
            .map_err(|_| "poisoned chunk lock")?;
        for scenario in scenarios {
            forced.insert(scenario.chunk());
            loading.add_force_ticket(scenario.chunk());
        }
        loading.send_change();
    };
    world.update_active_chunks();
    for scenario in scenarios {
        world
            .level
            .try_get_or_fetch_chunk(scenario.chunk(), |_| ())
            .await
            .ok_or("could not load test chunk")?;
    }
    server.tick();
    let mut traces = vec![vec![]; scenarios.len()];
    let last = scenarios
        .iter()
        .map(|s| s.ticks)
        .max()
        .ok_or("no scenarios")?;
    for tick in 0..=last {
        for scenario in scenarios {
            scenario.apply(&world, tick)?;
        }
        if tick > 0 {
            let before = world.get_world_age();
            server.tick();
            if world.get_world_age() != before + 1 {
                return Err("server tick did not advance".into());
            }
        }
        for (scenario, trace) in scenarios.iter().zip(&mut traces) {
            if tick <= scenario.ticks {
                let chunk = scenario.chunk();
                if !world.level.is_chunk_loaded(&chunk)
                    || !world
                        .active_chunks
                        .read()
                        .map_err(|_| "poisoned active set")?
                        .contains(&chunk)
                {
                    return Err(format!("inactive lane {}", scenario.lane).into());
                }
                trace.push(scenario.observe(&world));
            }
        }
    }
    Ok(traces)
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let input = fs::read(args.next().ok_or("missing input")?)?;
    let output = args.next().ok_or("missing output")?;
    let root = tempfile::tempdir()?;
    let basic = BasicConfiguration {
        default_level_name: root.path().join("world").to_string_lossy().into_owned(),
        seed: Seed(0),
        ..Default::default()
    };
    let mut advanced = AdvancedConfiguration::default();
    advanced.networking.java.enabled = false;
    advanced.networking.bedrock.enabled = false;
    advanced.networking.management.enabled = false;
    advanced.plugins.enabled = false;
    let server = Server::new(
        basic,
        advanced,
        TelemetryConfig {
            enabled: false,
            ..Default::default()
        },
        VanillaData::load(),
        Vec::new(),
    )
    .await?;
    let result = async {
        if args.next().is_some_and(|mode| mode == "entities") {
            entities::replay(&server, &input, Path::new(&output)).await
        } else {
            let scenarios: Vec<Scenario> = serde_json::from_slice(&input)?;
            let traces = replay(&server, &scenarios).await?;
            fs::write(output, serde_json::to_vec(&traces)?)?;
            Ok(())
        }
    }
    .await;
    server.shutdown().await;
    result
}
