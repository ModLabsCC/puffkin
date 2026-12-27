//! Ticks and updates every block of a selection.

use std::{sync::Arc, time::Instant};

use puffkin_core::{entity::player::Player, world::World};
use puffkin_data::fluid::Fluid;
use puffkin_protocol::ser::{NetworkReadExt, ReadingError};
use puffkin_util::{
    math::{position::BlockPos, vector2::Vector2, vector3::Vector3},
    text::TextComponent,
};
use rustc_hash::FxHashMap;

use crate::{
    Axiom,
    chunk_loads::{ChunkLoads, Next},
    context::Context,
    permission::Permission,
    place::WITHOUT_UPDATES,
    player::MAX_NAME_LENGTH,
    queue::{self, Operation},
    wire::read_list,
};

/// From here on, everyone is told why the server lags.
const LARGE_AREA: i64 = 1_048_576;

/// Boxes end after this many chunks in every direction: what players can have loaded around
/// them, or what the config allows to load.
const MIN_BOX_DISTANCE: u32 = 32;
const MAX_BOX_DISTANCE: u32 = 512;

/// The blocks of a section: one row for every `z << 4 | y` with one bit for every `x`.
type Rows = Box<[u16; 256]>;
/// The sections of a chunk by their height.
type ChunkRows = Vec<(i32, Rows)>;

enum Area {
    Sections(FxHashMap<Vector2<i32>, ChunkRows>),
    Box { min: BlockPos, max: BlockPos },
}

/// `TickBlocksPacketListener`.
pub fn tick_blocks(context: Context, reader: &mut &[u8]) -> Result<(), ReadingError> {
    let name = reader.get_str_bounded(MAX_NAME_LENGTH)?;
    let world = context.player.world();
    let (area, chunks, count) = match reader.get_u8()? {
        0 => {
            let sections = read_list(reader, reader.len(), read_section)?;
            let count = sections
                .iter()
                .flat_map(|(_, rows)| rows.iter())
                .map(|row| i64::from(row.count_ones()))
                .sum();
            let mut chunks: FxHashMap<_, Vec<_>> = FxHashMap::default();
            for (section, rows) in sections {
                chunks
                    .entry(Vector2::new(section.x, section.z))
                    .or_default()
                    .push((section.y, rows));
            }
            let positions = chunks.keys().copied().collect();
            (Area::Sections(chunks), positions, count)
        }
        1 => {
            let a = BlockPos::from_i64(reader.get_i64_be()?).0;
            let b = BlockPos::from_i64(reader.get_i64_be()?).0;
            let min = Vector3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z));
            let max = Vector3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z));
            let size = |min: i32, max: i32| i64::from(max) - i64::from(min) + 1;
            let count = size(min.x, max.x) * size(min.y, max.y) * size(min.z, max.z);
            let chunks = chunks_of_box(context, min, max);
            let (min, max) = (BlockPos(min), BlockPos(max));
            (Area::Box { min, max }, chunks, count)
        }
        other => {
            return Err(ReadingError::Message(format!("unknown selection {other}")));
        }
    };
    if !context.may(Permission::BuildDangerousTick) || !context.may_modify(&world, &name) {
        return Ok(());
    }
    if count > LARGE_AREA {
        let player = &context.player.gameprofile.name;
        broadcast(
            context.player,
            &format!("{player} updates and ticks {count} blocks with Axiom. The server may lag."),
        );
    }
    let operation = TickBlocks {
        player: context.player.clone(),
        area,
        loads: ChunkLoads::new(chunks),
        chunk: None,
        started: (count > LARGE_AREA).then(Instant::now),
    };
    queue::add(context.axiom, &world, Box::new(operation));
    Ok(())
}

fn read_section(reader: &mut &[u8]) -> Result<(Vector3<i32>, Rows), ReadingError> {
    let section = BlockPos::from_i64(reader.get_i64_be()?).0;
    let mut rows = Rows::new([0; 256]);
    for row in &mut *rows {
        *row = reader.get_u16_be()?;
    }
    Ok((section, rows))
}

/// Those that can be loaded. A box can be as large as the world.
fn chunks_of_box(context: Context, min: Vector3<i32>, max: Vector3<i32>) -> Vec<Vector2<i32>> {
    let center = context.player.position().to_block_pos().chunk_position();
    let distance = context
        .axiom
        .config
        .max_chunk_load_distance
        .clamp(MIN_BOX_DISTANCE, MAX_BOX_DISTANCE) as i32;
    let range = |min: i32, max: i32, center: i32| {
        (min >> 4).max(center - distance)..=(max >> 4).min(center + distance)
    };
    range(min.x, max.x, center.x)
        .flat_map(|x| range(min.z, max.z, center.y).map(move |z| Vector2::new(x, z)))
        .collect()
}

fn broadcast(player: &Player, message: &str) {
    let server = player.world().server.upgrade();
    if let Some(server) = server {
        let message = TextComponent::text(message.to_string());
        server.for_each_player(|player| player.send_system_message(&message));
    }
}

struct TickBlocks {
    player: Arc<Player>,
    area: Area,
    loads: ChunkLoads,
    /// The chunk it works on and the sections that are left.
    chunk: Option<(Vector2<i32>, ChunkRows)>,
    /// Set if everyone was told about it.
    started: Option<Instant>,
}

impl Area {
    fn sections(&mut self, world: &World, chunk: Vector2<i32>) -> ChunkRows {
        let (min, max) = match self {
            Self::Sections(sections) => return sections.remove(&chunk).unwrap_or_default(),
            Self::Box { min, max } => (min.0, max.0),
        };
        let is_inside = |min: i32, max: i32, section: i32, offset: usize| {
            (min..=max).contains(&(section * 16 + offset as i32))
        };
        let row = (0..16)
            .filter(|x| is_inside(min.x, max.x, chunk.x, *x))
            .fold(0, |row: u16, x| row | 1 << x);
        let bottom = min.y.max(world.get_bottom_y()) >> 4;
        let top = max.y.min(world.get_top_y()) >> 4;
        (bottom..=top)
            .map(|section| {
                let mut rows = Box::new([0; 256]);
                for (index, value) in rows.iter_mut().enumerate() {
                    if is_inside(min.y, max.y, section, index & 15)
                        && is_inside(min.z, max.z, chunk.y, index >> 4)
                    {
                        *value = row;
                    }
                }
                (section, rows)
            })
            .collect()
    }
}

impl Operation for TickBlocks {
    fn run(&mut self, axiom: &Axiom, world: &Arc<World>, deadline: Instant) -> bool {
        loop {
            if let Some((chunk, sections)) = &mut self.chunk {
                if let Some((section, rows)) = sections.pop() {
                    tick_section(world, Vector3::new(chunk.x, section, chunk.y), &rows);
                } else {
                    world.release_chunk(*chunk);
                    self.chunk = None;
                }
            } else {
                let center = self.player.position().to_block_pos().chunk_position();
                let distance = axiom.config.max_chunk_load_distance;
                match self.loads.next(world, center, distance) {
                    Next::Chunk(chunk) => {
                        self.chunk = Some((chunk, self.area.sections(world, chunk)));
                    }
                    Next::Later => return false,
                    Next::Done => break,
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
        }
        if let Some(started) = self.started {
            let seconds = started.elapsed().as_secs_f32().round();
            broadcast(
                &self.player,
                &format!("Done updating and ticking blocks (took {seconds}s)"),
            );
        }
        true
    }
}

fn tick_section(world: &Arc<World>, section: Vector3<i32>, rows: &Rows) {
    for (index, row) in rows.iter().enumerate() {
        for x in (0..16).filter(|x| row & 1 << x != 0) {
            let position = BlockPos::new(
                section.x * 16 + x,
                section.y * 16 + (index as i32 & 15),
                section.z * 16 + (index as i32 >> 4),
            );
            tick_block(world, &position);
        }
    }
}

fn tick_block(world: &Arc<World>, position: &BlockPos) {
    let id = world.get_block_state_id(position);
    if id.to_state().is_air() {
        return;
    }
    let fluid = Fluid::of_block_state(id);
    if fluid.id != Fluid::EMPTY.id
        && let Some(behaviour) = world.block_registry.get_puffkin_fluid(fluid.id)
    {
        behaviour.on_scheduled_tick(world, fluid, position);
    }
    // Water and lava themselves don't depend on the shapes around them.
    if Fluid::from_state_id(id).is_some() {
        return;
    }
    let updated = world.update_from_neighbor_shapes(id, position);
    if updated != id {
        world.set_block_state(position, updated, WITHOUT_UPDATES);
    }
}
