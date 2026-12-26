//! Generates the areas that Soulshale's `WorldSweep` recorded on vanilla and compares them.
//!
//! Usage: `world_sweep <area.bin.gz> <out.json>`. See `tools/parity/README.md`.
#![expect(
    clippy::print_stderr,
    reason = "a developer tool reports to its caller"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs::File;
use std::io::{BufReader, Read};

use flate2::read::GzDecoder;
use generated_area::{ChunkHash, GeneratedArea, marks_and_ticks};
use puffkin_core::block::entities::block_entity_from_nbt;
use puffkin_data::BlockStateId;
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use puffkin_util::math::vector3::Vector3;
use puffkin_world::ProtoChunk;
use serde_json::{Value, json};

#[path = "../tests/server/world/generated_area.rs"]
mod generated_area;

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

/// The value as vanilla's `NbtOps` turns it into JSON.
fn json_of(tag: &NbtTag) -> Value {
    match tag {
        NbtTag::End => Value::Null,
        NbtTag::Byte(value) => json!(value),
        NbtTag::Short(value) => json!(value),
        NbtTag::Int(value) => json!(value),
        NbtTag::Long(value) => json!(value),
        NbtTag::Float(value) => json!(value),
        NbtTag::Double(value) => json!(value),
        NbtTag::ByteArray(values) => json!(values),
        NbtTag::String(value) => json!(value),
        NbtTag::List(values) => values.iter().map(json_of).collect(),
        NbtTag::Compound(values) => compound_json(values),
        NbtTag::IntArray(values) => json!(values),
        NbtTag::LongArray(values) => json!(values),
    }
}

fn compound_json(nbt: &NbtCompound) -> Value {
    nbt.child_tags
        .iter()
        .map(|(key, tag)| (key.to_string(), json_of(tag)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[derive(Default)]
struct BlockEntities {
    missing: Vec<String>,
    extra: Vec<String>,
    /// Position and type, then the path, vanilla's value and ours of each difference.
    data: Vec<Value>,
}

/// What Puffkin saves once the chunk has been loaded, which is also what vanilla recorded.
fn saved_json(generated: &NbtCompound) -> Value {
    let mut saved = NbtCompound::new();
    if let Some(loaded) = block_entity_from_nbt(generated) {
        loaded.write_internal(&mut saved);
    }
    compound_json(&saved)
}

/// Collects the values that differ. A side can leave a value out if it is empty or the default.
fn find_differences(
    path: &str,
    vanilla: &Value,
    ours: &Value,
    default: &Value,
    found: &mut Vec<Value>,
) {
    // `{"text": "a"}` is the same text component as `"a"`.
    fn plain(value: &Value) -> &Value {
        match value.as_object() {
            Some(text) if text.len() == 1 => text.get("text").unwrap_or(value),
            _ => value,
        }
    }
    let (vanilla, ours) = (plain(vanilla), plain(ours));
    let optional = |value: &Value| {
        value == default
            || match value {
                Value::Array(values) => values.is_empty(),
                Value::Object(values) => values.is_empty(),
                value => value.as_f64() == Some(0.0),
            }
    };
    match (vanilla, ours) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: BTreeSet<_> = a.keys().chain(b.keys()).collect();
            for key in keys {
                let path = format!("{path}.{key}");
                find_differences(&path, &vanilla[key], &ours[key], &default[key], found);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (index, (vanilla, ours)) in a.iter().zip(b).enumerate() {
                let path = format!("{path}[{index}]");
                find_differences(&path, vanilla, ours, &Value::Null, found);
            }
        }
        (Value::Null, ours) if optional(ours) => {}
        (vanilla, Value::Null) if optional(vanilla) => {}
        _ if vanilla == ours => {}
        _ => found.push(json!([path, vanilla, ours])),
    }
}

/// The block entities that only one side has, and what differs in the others.
fn block_entities(details: &Value, ours: &ProtoChunk) -> BlockEntities {
    let mut generated: BTreeMap<_, _> = ours
        .pending_block_entities
        .iter()
        .map(|nbt| {
            let at = |key| i64::from(nbt.get_int(key).unwrap_or_default());
            ((at("x"), at("y"), at("z")), nbt)
        })
        .collect();
    let mut result = BlockEntities::default();
    let name = |(x, y, z), id: &str| format!("{x},{y},{z} {id}");
    for entry in details["block_entities"].as_array().into_iter().flatten() {
        let at = |index: usize| entry[index].as_i64().unwrap_or_default();
        let position = (at(0), at(1), at(2));
        let id = entry[3].as_str().unwrap_or_default();
        let Some(ours) = generated.remove(&position) else {
            result.missing.push(name(position, id));
            continue;
        };
        let our_id = ours.get_string("id").unwrap_or_default();
        // Vanilla's placeholder for a block entity that nothing has asked for yet.
        if id == "DUMMY" {
            continue;
        }
        if id != our_id {
            result.missing.push(name(position, id));
            result.extra.push(name(position, our_id));
            continue;
        }
        let mut fresh = NbtCompound::new();
        fresh.put_string("id", id.to_owned());
        for (key, value) in [("x", position.0), ("y", position.1), ("z", position.2)] {
            fresh.put_int(key, value as i32);
        }
        let mut differences = Vec::new();
        find_differences(
            id,
            &entry[4],
            &saved_json(ours),
            &saved_json(&fresh),
            &mut differences,
        );
        if !differences.is_empty() {
            result.data.push(json!([name(position, id), differences]));
        }
    }
    for (position, nbt) in generated {
        let id = nbt.get_string("id").unwrap_or_default();
        result.extra.push(name(position, id));
    }
    result
}

fn compare(
    reader: &mut Reader,
    area: &GeneratedArea,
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
    let mut hash = ChunkHash::new();
    for index in 0..sections * SECTION {
        let vanilla = reader.short()?;
        hash.add(&vanilla.to_be_bytes());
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
    let (mut post_processing, mut scheduled_ticks) = (Vec::new(), Vec::new());
    for (index, ours) in marks_and_ticks(ours).into_iter().enumerate() {
        let (count, differences) = if index < sections {
            (reader.int()?.into(), &mut post_processing)
        } else {
            (reader.long()?, &mut scheduled_ticks)
        };
        let vanilla = (count, reader.long()?);
        hash.add(&vanilla.0.to_be_bytes());
        hash.add(&vanilla.1.to_be_bytes());
        if ours != vanilla {
            differences.push(json!([index, vanilla, ours]));
        }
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
    let entities = block_entities(&details, ours);
    Ok(json!({
        "x": x,
        "z": z,
        "structures": structures,
        "vanilla_hash": hash.0,
        "blocks": blocks,
        "first": first,
        "swaps": swaps.json(),
        "biomes": biome_count,
        "biome_swaps": biome_swaps.json(),
        "heights": heights,
        "post_processing": post_processing,
        "scheduled_ticks": scheduled_ticks,
        "block_entities_missing": entities.missing,
        "block_entities_extra": entities.extra,
        "block_entity_data": entities.data,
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
    let mut area = GeneratedArea::new(&kind, seed)?;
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
