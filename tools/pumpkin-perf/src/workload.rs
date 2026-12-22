//! What the server has to do during a run.

use clap::ValueEnum;
use pumpkin_profiler::report::Report;
use serde::{Deserialize, Serialize};

use crate::bots::Movement;

/// Set before anybody joins. Random spawns and daylight would make two runs differ.
pub const RULES: [&str; 3] = [
    "gamerule spawn_mobs false",
    "gamerule advance_time false",
    "gamerule advance_weather false",
];
/// Away from the world spawn, so every bot loads its whole view after the teleport.
const ORIGIN: i32 = 2048;
/// Above all terrain.
const FLIGHT_HEIGHT: i32 = 250;
const FLOOR: i32 = 200;
const ARENA_SIZE: i32 = 64;
const MOBS: usize = 300;
const MOB_TYPES: [&str; 6] = ["cow", "sheep", "pig", "husk", "spider", "villager"];
const CLOCKS: i32 = 256;
const HOPPERS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Workload {
    /// Players who stand still.
    Idle,
    /// Players who fly apart through new terrain.
    Explore,
    /// Many players who walk close together.
    Crowd,
    /// Animals, monsters and villagers in a closed arena.
    Mobs,
    /// Observer clocks and hoppers.
    Redstone,
}

impl Workload {
    pub const fn default_bots(self) -> usize {
        match self {
            Self::Idle => 5,
            Self::Explore => 8,
            Self::Crowd => 50,
            Self::Mobs | Self::Redstone => 4,
        }
    }

    pub const fn movement(self) -> Movement {
        match self {
            Self::Idle => Movement::Stand,
            // 10 blocks per second, like sprint-flying in creative.
            Self::Explore => Movement::Fly(0.5),
            Self::Crowd | Self::Mobs | Self::Redstone => Movement::Circle,
        }
    }

    pub const fn start_position(self, bot: usize) -> (i32, i32, i32) {
        let bot = bot as i32;
        match self {
            Self::Explore => (ORIGIN, FLIGHT_HEIGHT, ORIGIN + bot * 1024),
            Self::Idle | Self::Crowd => {
                (ORIGIN + bot % 10 * 2, FLIGHT_HEIGHT, ORIGIN + bot / 10 * 2)
            }
            Self::Mobs | Self::Redstone => (
                // Circles stay inside one chunk, so no terrain is sent during the run.
                ORIGIN + ARENA_SIZE / 2 + 4 + bot % 2 * 8,
                FLOOR + 10,
                ORIGIN + ARENA_SIZE / 2 + 4 + bot / 2 * 8,
            ),
        }
    }

    /// Console commands that build the scene once the area is loaded.
    pub fn setup(self) -> Vec<String> {
        let mut commands = Vec::new();
        let end = ORIGIN + ARENA_SIZE - 1;
        match self {
            Self::Idle | Self::Explore | Self::Crowd => {}
            Self::Mobs => {
                commands.push(format!(
                    "fill {ORIGIN} {FLOOR} {ORIGIN} {end} {} {end} stone hollow",
                    FLOOR + 4
                ));
                commands.extend((0..MOBS).map(|index| {
                    let column = index as i32 % 20;
                    let row = index as i32 / 20;
                    format!(
                        "summon {} {} {} {}",
                        MOB_TYPES[index % MOB_TYPES.len()],
                        ORIGIN + 3 + column * 3,
                        FLOOR + 1,
                        ORIGIN + 3 + row * 3
                    )
                }));
            }
            Self::Redstone => {
                commands.push(format!(
                    "fill {ORIGIN} {FLOOR} {ORIGIN} {} {FLOOR} {} hopper",
                    ORIGIN + 31,
                    ORIGIN + HOPPERS as i32 / 32 - 1
                ));
                for index in 0..CLOCKS {
                    let x = ORIGIN + index % 16 * 4;
                    let z = ORIGIN + 20 + index / 16 * 2;
                    commands.push(format!("setblock {x} {FLOOR} {z} observer[facing=east]"));
                    commands.push(format!(
                        "setblock {} {FLOOR} {z} observer[facing=west]",
                        x + 1
                    ));
                }
            }
        }
        commands
    }

    /// Checks that the scene existed while the server was measured.
    pub fn problem(self, report: &Report) -> Option<String> {
        let mobs: usize = report
            .worlds
            .iter()
            .flat_map(|world| MOB_TYPES.map(|mob| world.entity_types.get(mob).copied()))
            .flatten()
            .sum();
        let scheduled: usize = report
            .worlds
            .iter()
            .map(|world| world.scheduled_blocks)
            .sum();
        let block_entities: usize = report.worlds.iter().map(|world| world.block_entities).sum();
        match self {
            // Some may die, but most have to be there.
            Self::Mobs if mobs < MOBS * 9 / 10 => {
                Some(format!("only {mobs} of {MOBS} mobs were alive"))
            }
            Self::Redstone if block_entities < HOPPERS => {
                Some(format!("only {block_entities} of {HOPPERS} hoppers exist"))
            }
            // A running clock always has a block tick waiting.
            Self::Redstone if scheduled < CLOCKS as usize / 2 => Some(format!(
                "only {scheduled} block ticks were waiting, so the {CLOCKS} clocks did not run"
            )),
            _ => None,
        }
    }
}
