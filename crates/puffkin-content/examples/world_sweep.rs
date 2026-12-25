//! Generates the areas that Soulshale's `WorldSweep` recorded on vanilla and compares them.
//!
//! Usage: `world_sweep <area.bin.gz> <out.json>`. See `tools/parity/README.md`.
#![expect(
    clippy::print_stderr,
    reason = "a developer tool reports to its caller"
)]

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fs::File;
use std::io::{BufReader, Read};

use flate2::read::GzDecoder;
use puffkin_blocks::registry::default_registry;
use puffkin_config::lighting::LightingEngineConfig;
use puffkin_core::block::registry::BlockRegistry;
use puffkin_data::dimension::Dimension;
use puffkin_data::{Block, BlockState, BlockStateId, Mirror, Rotation, biome::Biome};
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use puffkin_util::world_seed::Seed;
use puffkin_world::ProtoChunk;
use puffkin_world::chunk_system::{Cache, Chunk, StagedChunkEnum};
use puffkin_world::generation::generator::WorldGenerator;
use puffkin_world::generation::get_world_gen_with_settings;
use puffkin_world::generation::proto_chunk::GenerationCache;
use puffkin_world::world::{BlockAccessor, WorldPortalExt};
use puffkin_world::world_info::FlatLevelGeneratorPreset;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const MAGIC: i32 = 0x5653_5750;
const FORMAT: i32 = 2;
const SECTION: usize = 16 * 16 * 16;
const OWN_BIOMES: std::ops::RangeInclusive<i32> = 2..=13;
const HEIGHTMAPS: [&str; 4] = [
    "WORLD_SURFACE",
    "OCEAN_FLOOR",
    "MOTION_BLOCKING",
    "MOTION_BLOCKING_NO_LEAVES",
];

struct Blocks(std::sync::Arc<BlockRegistry>);

impl WorldPortalExt for Blocks {
    fn can_place_at(
        &self,
        block: &Block,
        state: &BlockState,
        accessor: &dyn BlockAccessor,
        pos: &BlockPos,
    ) -> bool {
        self.0
            .can_place_at(None, None, accessor, None, block, state, pos, None, None)
    }

    fn mirror(&self, block: &Block, state: BlockStateId, mirror: Mirror) -> &'static BlockState {
        self.0.mirror(block, state, mirror)
    }

    fn rotate(&self, block: &Block, state: BlockStateId, turn: Rotation) -> &'static BlockState {
        self.0.rotate(block, state, turn)
    }

    fn spawn_mobs_for_chunk_generation(
        &self,
        _cache: &mut dyn GenerationCache,
        _biome: &'static Biome,
        _chunk_x: i32,
        _chunk_z: i32,
    ) {
    }
}

struct Reader(BufReader<GzDecoder<File>>);

impl Reader {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.0.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn short(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.bytes()?))
    }

    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.bytes()?))
    }

    fn long(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.bytes()?))
    }

    fn text(&mut self, length: usize) -> Result<String> {
        let mut bytes = vec![0; length];
        self.0.read_exact(&mut bytes)?;
        Ok(String::from_utf8(bytes)?)
    }

    fn name(&mut self) -> Result<String> {
        let length = self.short()?;
        self.text(length.into())
    }
}

/// Our side of an area, generated in the order the sweep uses: the features of every chunk of
/// the area and one ring around it, z in the outer loop.
struct Area {
    generator: Box<WorldGenerator>,
    blocks: Blocks,
    chunks: HashMap<(i32, i32), Chunk>,
}

impl Area {
    fn new(kind: &str, seed: i64) -> Result<Self> {
        let (dimension, settings) = match kind {
            "overworld" | "flat" => (Dimension::OVERWORLD, None),
            "nether" => (Dimension::THE_NETHER, None),
            "end" => (Dimension::THE_END, None),
            "amplified" => (Dimension::OVERWORLD, Some("minecraft:amplified")),
            "large_biomes" => (Dimension::OVERWORLD, Some("minecraft:large_biomes")),
            _ => return Err(format!("unknown kind {kind}").into()),
        };
        let flat = FlatLevelGeneratorPreset::from_name("classic_flat")
            .ok_or("no classic flat preset")?
            .settings;
        let generator = get_world_gen_with_settings(
            Seed(seed as u64),
            dimension,
            kind == "flat",
            flat.to_flat_layers(),
            flat.biome,
            settings,
        );
        Ok(Self {
            generator,
            blocks: Blocks(default_registry()),
            chunks: HashMap::new(),
        })
    }

    /// Runs one stage of a chunk with the `radius` around it, which has to be there.
    fn advance(&mut self, x: i32, z: i32, radius: i32, stage: StagedChunkEnum) {
        let mut cache = Cache::new(x - radius, z - radius, radius * 2 + 1);
        for chunk_x in x - radius..=x + radius {
            for chunk_z in z - radius..=z + radius {
                let chunk = self.chunks.remove(&(chunk_x, chunk_z)).unwrap_or_else(|| {
                    Chunk::Proto(Box::new(ProtoChunk::new(chunk_x, chunk_z, &self.generator)))
                });
                cache.chunks.push(chunk);
            }
        }
        cache.advance(
            stage,
            &self.generator,
            &self.blocks,
            &LightingEngineConfig::Default,
        );
        for chunk in cache.chunks {
            let Chunk::Proto(proto) = &chunk else {
                continue;
            };
            self.chunks.insert((proto.x, proto.z), chunk);
        }
    }

    fn proto(&self, x: i32, z: i32) -> Result<&ProtoChunk> {
        match self.chunks.get(&(x, z)) {
            Some(Chunk::Proto(chunk)) => Ok(chunk),
            _ => Err(format!("chunk {x} {z} was not generated").into()),
        }
    }

    fn generate(&mut self, x0: i32, z0: i32, size: i32) {
        for (stage, ring) in [
            (StagedChunkEnum::Biomes, 3),
            (StagedChunkEnum::StructureStart, 3),
            (StagedChunkEnum::StructureReferences, 3),
            (StagedChunkEnum::Noise, 2),
            (StagedChunkEnum::Surface, 2),
            (StagedChunkEnum::Carvers, 2),
            (StagedChunkEnum::Features, 1),
        ] {
            let radius = stage.get_direct_radius();
            for z in z0 - ring..z0 + size + ring {
                for x in x0 - ring..x0 + size + ring {
                    self.advance(x, z, radius, stage);
                }
            }
        }
    }
}

/// How often each vanilla block has another one of ours in its place.
#[derive(Default)]
struct Swaps(BTreeMap<(String, String), usize>);

impl Swaps {
    fn add(&mut self, vanilla: String, ours: String) {
        *self.0.entry((vanilla, ours)).or_default() += 1;
    }

    fn json(&self) -> Value {
        let mut swaps: Vec<_> = self.0.iter().collect();
        swaps.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        json!(
            swaps
                .iter()
                .take(12)
                .map(|((vanilla, ours), count)| json!([vanilla, ours, count]))
                .collect::<Vec<_>>()
        )
    }
}

fn block_name(id: u16) -> String {
    BlockStateId::new(id).map_or_else(
        || format!("unknown state {id}"),
        |state| state.to_block().name.to_owned(),
    )
}

/// The block entities that only vanilla has, and those that only we have.
fn block_entities(details: &Value, ours: &ProtoChunk) -> (Vec<String>, Vec<String>) {
    let generated: Vec<(String, &str)> = ours
        .pending_block_entities
        .iter()
        .map(|nbt| {
            let at = |key| nbt.get_int(key).unwrap_or_default();
            let position = format!("{},{},{}", at("x"), at("y"), at("z"));
            (position, nbt.get_string("id").unwrap_or_default())
        })
        .collect();
    let vanilla: Vec<String> = details["block_entities"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            let position = format!("{},{},{}", e[0], e[1], e[2]);
            let mut id = e[3].as_str().unwrap_or_default();
            // Vanilla's placeholder for a block entity that nothing has asked for yet.
            if id == "DUMMY"
                && let Some((_, ours)) = generated.iter().find(|(at, _)| *at == position)
            {
                id = ours;
            }
            format!("{position} {id}")
        })
        .collect();
    let generated: Vec<String> = generated
        .into_iter()
        .map(|(position, id)| format!("{position} {id}"))
        .collect();
    let without = |a: &[String], b: &[String]| -> Vec<String> {
        a.iter().filter(|e| !b.contains(e)).cloned().collect()
    };
    (without(&vanilla, &generated), without(&generated, &vanilla))
}

/// Reads one chunk of the recording and compares ours with it.
fn compare(
    reader: &mut Reader,
    area: &Area,
    min_y: i32,
    height: i32,
    biomes: &mut Vec<String>,
) -> Result<Value> {
    let (x, z) = (reader.int()?, reader.int()?);
    let ours = area.proto(x, z)?;
    let sections = height as usize / 16;
    let position = |index: usize| {
        let (y, z, x) = (index / 256, index / 16 % 16, index % 16);
        Vector3::new(x as i32, min_y + y as i32, z as i32)
    };
    let (mut blocks, mut first, mut swaps) = (0, Value::Null, Swaps::default());
    for index in 0..sections * SECTION {
        let vanilla = reader.short()?;
        let at = position(index);
        let state = ours.get_block_state(&at).as_u16();
        if state != vanilla {
            blocks += 1;
            swaps.add(block_name(vanilla), block_name(state));
            if first.is_null() {
                first = json!([x * 16 + at.x, at.y, z * 16 + at.z, vanilla, state]);
            }
        }
    }
    let (mut biome_count, mut biome_swaps) = (0, Swaps::default());
    for index in 0..sections * SECTION {
        let vanilla = usize::from(reader.short()?);
        if vanilla == biomes.len() {
            biomes.push(reader.name()?);
        }
        let at = position(index);
        // Closer to the border the biome can come from the neighbour chunk.
        if !OWN_BIOMES.contains(&at.x) || !OWN_BIOMES.contains(&at.z) {
            continue;
        }
        let ours = ours.get_terrain_gen_biome(x * 16 + at.x, at.y, z * 16 + at.z);
        let name = biomes.get(vanilla).ok_or("a biome without a name")?;
        if name.trim_start_matches("minecraft:") != ours.registry_id {
            biome_count += 1;
            biome_swaps.add(name.clone(), ours.registry_id.to_owned());
        }
    }
    let ours_heights = [
        &ours.flat_surface_height_map,
        &ours.flat_ocean_floor_height_map,
        &ours.flat_motion_blocking_height_map,
        &ours.flat_motion_blocking_no_leaves_height_map,
    ];
    let mut heights = BTreeMap::new();
    for (name, ours) in HEIGHTMAPS.iter().zip(ours_heights) {
        for index in 0..256 {
            let vanilla = reader.int()?;
            // Ours are in x, z order.
            let value = ours[index % 16 * 16 + index / 16];
            if i32::from(value) != vanilla {
                let entry = heights
                    .entry(*name)
                    .or_insert_with(|| (0, index, vanilla, value));
                entry.0 += 1;
            }
        }
    }
    for _ in 0..sections {
        reader.int()?;
        reader.long()?;
    }
    for _ in 0..4 {
        reader.long()?;
    }
    let length = reader.int()?;
    let details: Value = serde_json::from_str(&reader.text(length as usize)?)?;
    let mut structures: Vec<&str> = details["references"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, _)| name.as_str())
        .collect();
    structures.sort_unstable();
    let (missing, extra) = block_entities(&details, ours);
    Ok(json!({
        "x": x,
        "z": z,
        "structures": structures,
        "blocks": blocks,
        "first": first,
        "swaps": swaps.json(),
        "biomes": biome_count,
        "biome_swaps": biome_swaps.json(),
        "heights": heights,
        "block_entities_missing": missing,
        "block_entities_extra": extra,
    }))
}

fn run(recording: &str, out: &str) -> Result<()> {
    let mut reader = Reader(BufReader::new(GzDecoder::new(File::open(recording)?)));
    if reader.int()? != MAGIC || reader.int()? != FORMAT {
        return Err("not a world sweep recording of format 2".into());
    }
    let kind = reader.name()?;
    let seed = reader.long()?;
    let (min_y, height) = (reader.int()?, reader.int()?);
    let (x0, z0, size) = (reader.int()?, reader.int()?, reader.int()?);
    let mut area = Area::new(&kind, seed)?;
    area.generate(x0, z0, size);
    let mut biomes = Vec::new();
    let mut chunks = Vec::new();
    for _ in 0..size * size {
        chunks.push(compare(&mut reader, &area, min_y, height, &mut biomes)?);
    }
    let area = json!({
        "kind": kind,
        "seed": seed,
        "area": [x0, z0, size],
        "biomes": biomes,
        "chunks": chunks,
    });
    std::fs::write(out, area.to_string())?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [recording, out] = arguments.as_slice() else {
        eprintln!("usage: world_sweep <area.bin.gz> <out.json>");
        return std::process::ExitCode::from(2);
    };
    if let Err(error) = run(recording, out) {
        eprintln!("{recording}: {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
