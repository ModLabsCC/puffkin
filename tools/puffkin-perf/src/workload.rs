//! What the server has to do during a run.

use clap::ValueEnum;
use puffkin_profiler::report::Report;
use puffkin_util::math::vector3::Vector3;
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
/// So that a farm with 128 layers fits.
const FARM_FLOOR: i32 = 190;
const FARMS_PER_ROW: i32 = 4;
/// Between the corners of two farms.
const FARM_SPACING: i32 = 112;
/// Torch clocks next to each other in the `dust` and `repeaters` scenes.
const CLOCKS_PER_ROW: i32 = 8;
const CLOCK_DEPTH: i32 = 4;
/// Layers of the `machine` scene. Each is a floor with a repeater on almost every block.
const LAYERS: i32 = 59;
/// Rows of the `machine` scene that share a clock.
const ROWS_PER_CLOCK: i32 = 8;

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
    /// Torch clocks that are mostly dust.
    Dust,
    /// Torch clocks that are mostly repeaters.
    Repeaters,
    /// One huge machine: torch towers that switch rows of repeaters in every layer.
    Machine,
    /// The farms of `--schematic`, with one player at each.
    Farm,
}

impl Workload {
    pub const fn default_bots(self) -> usize {
        match self {
            Self::Idle => 5,
            Self::Explore => 8,
            Self::Crowd => 50,
            Self::Mobs | Self::Redstone | Self::Dust | Self::Repeaters | Self::Machine => 4,
            Self::Farm => 1,
        }
    }

    pub const fn movement(self) -> Movement {
        match self {
            Self::Idle => Movement::Stand,
            // 10 blocks per second, like sprint-flying in creative.
            Self::Explore => Movement::Fly(0.5),
            Self::Crowd
            | Self::Mobs
            | Self::Redstone
            | Self::Dust
            | Self::Repeaters
            | Self::Machine
            | Self::Farm => Movement::Circle,
        }
    }

    pub const fn start_position(self, bot: usize) -> (i32, i32, i32) {
        let bot = bot as i32;
        match self {
            Self::Explore => (ORIGIN, FLIGHT_HEIGHT, ORIGIN + bot * 1024),
            Self::Idle | Self::Crowd => {
                (ORIGIN + bot % 10 * 2, FLIGHT_HEIGHT, ORIGIN + bot / 10 * 2)
            }
            Self::Mobs | Self::Redstone | Self::Dust | Self::Repeaters => (
                // Circles stay inside one chunk, so no terrain is sent during the run.
                ORIGIN + ARENA_SIZE / 2 + 4 + bot % 2 * 8,
                FLOOR + 10,
                ORIGIN + ARENA_SIZE / 2 + 4 + bot / 2 * 8,
            ),
            // In front of the machine, which fills the arena.
            Self::Machine => (
                ORIGIN - 28 + bot % 2 * 8,
                FLOOR + 10,
                ORIGIN + ARENA_SIZE / 2 + 4 + bot / 2 * 8,
            ),
            Self::Farm => {
                let (x, z) = farm_corner(bot);
                (x - 12, FLOOR + 10, z + 4)
            }
        }
    }

    /// Console commands that build the scene once the area is loaded, in steps that are sent one
    /// game tick apart.
    pub fn setup(self) -> Vec<Vec<String>> {
        let mut commands = Vec::new();
        let end = ORIGIN + ARENA_SIZE - 1;
        match self {
            // Farms come from files, see `paste_farms`.
            Self::Idle | Self::Explore | Self::Crowd | Self::Farm => {}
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
            Self::Dust => return torch_clocks(7, dust_loop),
            Self::Repeaters => return torch_clocks(11, repeater_loop),
            Self::Machine => return machine(),
        }
        vec![commands]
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
            Self::Redstone | Self::Dust | Self::Repeaters if scheduled < CLOCKS as usize / 2 => {
                Some(format!(
                    "only {scheduled} block ticks were waiting, so the {CLOCKS} clocks did not run"
                ))
            }
            Self::Machine if scheduled < CLOCKS as usize => Some(format!(
                "only {scheduled} block ticks were waiting, so the machine did not run"
            )),
            _ => None,
        }
    }
}

/// The lowest corner of a farm.
const fn farm_corner(index: i32) -> (i32, i32) {
    (
        ORIGIN + index % FARMS_PER_ROW * FARM_SPACING,
        ORIGIN + index / FARMS_PER_ROW * FARM_SPACING,
    )
}

pub const fn farm_origin(index: usize) -> Vector3<i32> {
    let (x, z) = farm_corner(index as i32);
    Vector3::new(x, FARM_FLOOR, z)
}

/// The command that places a farm from the folder with the schematics.
pub fn paste_farm(index: usize, name: &str) -> String {
    let Vector3 { x, y, z } = farm_origin(index);
    format!("schematic paste {name} {x} {y} {z}")
}

/// Clocks along one edge switch the lowest torches, which switch the ones above them. Every torch
/// feeds a row of repeaters.
fn machine() -> Vec<Vec<String>> {
    let (x, z) = (ORIGIN, ORIGIN);
    let (end_x, end_z) = (x + ARENA_SIZE - 1, z + ARENA_SIZE - 1);
    let mut steps: Vec<Vec<String>> = (0..LAYERS)
        .map(|layer| {
            let floor = FLOOR + 1 + layer * 2;
            let y = floor + 1;
            // As they are while the clocks are off.
            let lit = layer % 2 == 0;
            vec![
                format!("fill {x} {floor} {z} {end_x} {floor} {end_z} stone"),
                format!("fill {x} {y} {z} {x} {y} {end_z} redstone_torch[lit={lit}]"),
                format!(
                    "fill {} {y} {z} {end_x} {y} {end_z} repeater[facing=west,powered={lit}]",
                    x + 1
                ),
            ]
        })
        .collect();
    let y = FLOOR + 1;
    let clocks = || (z..end_z).step_by(ROWS_PER_CLOCK as usize);
    steps.extend(clocks().map(|z| {
        let last = z + ROWS_PER_CLOCK - 1;
        let (line, back) = (x - 2, x - 4);
        vec![
            format!("fill {back} {FLOOR} {z} {} {FLOOR} {last} stone", x - 1),
            format!(
                "fill {} {y} {z} {} {y} {last} repeater[facing=west]",
                x - 1,
                x - 1
            ),
            format!("fill {line} {y} {z} {line} {y} {last} redstone_wire"),
            format!(
                "setblock {} {y} {} repeater[facing=east,delay=4]",
                x - 3,
                z + 2
            ),
            format!("setblock {back} {y} {} redstone_wire", z + 2),
            format!(
                "setblock {back} {y} {} repeater[facing=south,delay=4]",
                z + 1
            ),
            format!("setblock {back} {y} {z} stone"),
        ]
    }));
    steps.push(
        clocks()
            .map(|z| {
                format!(
                    "setblock {} {y} {z} redstone_wall_torch[facing=east]",
                    x - 3
                )
            })
            .collect(),
    );
    steps
}

/// Builds one loop, copies it, and lights the torch of one row after the other. Clocks that all
/// switch in the same tick would leave the ticks between them empty.
fn torch_clocks(end: i32, wiring: fn(i32, i32) -> Vec<String>) -> Vec<Vec<String>> {
    let (x, y, z) = (ORIGIN, FLOOR + 1, ORIGIN);
    let width = end + 2;
    let mut build = vec![
        format!("fill {x} {FLOOR} {z} {} {FLOOR} {} stone", x + end, z + 2),
        format!("setblock {x} {y} {z} stone"),
    ];
    build.extend(wiring(x, z));
    let clone = |columns: i32, rows: i32, to_x: i32, to_z: i32| {
        format!(
            "clone {x} {FLOOR} {z} {} {y} {} {to_x} {FLOOR} {to_z}",
            x + columns * width - 1,
            z + rows * CLOCK_DEPTH - 1
        )
    };
    let rows = CLOCKS / CLOCKS_PER_ROW;
    let doublings = |count: i32| (0..count.ilog2()).map(|step| 1 << step);
    build
        .extend(doublings(CLOCKS_PER_ROW).map(|columns| clone(columns, 1, x + columns * width, z)));
    build
        .extend(doublings(rows).map(|rows| clone(CLOCKS_PER_ROW, rows, x, z + rows * CLOCK_DEPTH)));

    let mut steps = vec![build];
    steps.extend((0..rows).map(|row| {
        (0..CLOCKS_PER_ROW)
            .map(|column| {
                format!(
                    "setblock {} {y} {} redstone_wall_torch[facing=east]",
                    x + column * width + 1,
                    z + row * CLOCK_DEPTH
                )
            })
            .collect()
    }));
    steps
}

/// From the torch along the first row, back along the third and into the block of the torch.
fn dust_loop(x: i32, z: i32) -> Vec<String> {
    let y = FLOOR + 1;
    vec![
        format!("setblock {x} {y} {} repeater[facing=south,delay=2]", z + 1),
        format!("fill {} {y} {z} {} {y} {z} redstone_wire", x + 2, x + 7),
        format!("setblock {} {y} {} redstone_wire", x + 7, z + 1),
        format!(
            "fill {x} {y} {} {} {y} {} redstone_wire",
            z + 2,
            x + 7,
            z + 2
        ),
    ]
}

/// The same way as [`dust_loop`] with repeaters instead of most of the dust.
fn repeater_loop(x: i32, z: i32) -> Vec<String> {
    let y = FLOOR + 1;
    let (end, back) = (x + 11, z + 2);
    vec![
        format!("setblock {x} {y} {} repeater[facing=south]", z + 1),
        format!(
            "fill {} {y} {z} {} {y} {z} repeater[facing=west]",
            x + 2,
            end - 1
        ),
        format!(
            "fill {} {y} {back} {} {y} {back} repeater[facing=east]",
            x + 1,
            end - 1
        ),
        format!("fill {end} {y} {z} {end} {y} {back} redstone_wire"),
        format!("setblock {x} {y} {back} redstone_wire"),
    ]
}
