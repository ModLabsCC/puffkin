//! The hashes that clients send instead of an item's components, like vanilla's `HashOps.CRC32C_INSTANCE`.

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

const TAG_EMPTY: u8 = 1;
const TAG_MAP_START: u8 = 2;
const TAG_MAP_END: u8 = 3;
const TAG_LIST_START: u8 = 4;
const TAG_LIST_END: u8 = 5;
const TAG_BYTE: u8 = 6;
const TAG_SHORT: u8 = 7;
const TAG_INT: u8 = 8;
const TAG_LONG: u8 = 9;
const TAG_FLOAT: u8 = 10;
const TAG_DOUBLE: u8 = 11;
const TAG_STRING: u8 = 12;
const TAG_BOOLEAN: u8 = 13;
const TAG_BYTE_ARRAY_START: u8 = 14;
const TAG_BYTE_ARRAY_END: u8 = 15;
const TAG_INT_ARRAY_START: u8 = 16;
const TAG_INT_ARRAY_END: u8 = 17;
const TAG_LONG_ARRAY_START: u8 = 18;
const TAG_LONG_ARRAY_END: u8 = 19;

/// What a byte in the NBT stands for. NBT has no booleans, but the hash of `true` is not that of `1b`.
#[derive(Clone, Copy)]
enum Bytes {
    Boolean,
    Number,
    /// The value and everything in it is NBT that the game does not interpret.
    Raw,
}

impl Bytes {
    fn of_field(self, key: &str) -> Self {
        match key.strip_prefix("minecraft:").unwrap_or(key) {
            _ if matches!(self, Self::Raw) => Self::Raw,
            "custom_data" | "entity_data" | "bucket_entity_data" | "block_entity_data"
            | "payload" => Self::Raw,
            "amplifier" | "flight_duration" => Self::Number,
            _ => Self::Boolean,
        }
    }
}

/// The hash of a component from what vanilla's codec saves it as.
pub(super) fn of_component(name: &str, data: &NbtTag) -> i32 {
    of_tag(data, Bytes::Boolean.of_field(name)).cast_signed()
}

fn of_tag(tag: &NbtTag, bytes: Bytes) -> u32 {
    match tag {
        NbtTag::End => crc32c::crc32c(&[TAG_EMPTY]),
        NbtTag::Byte(value) => {
            let kind = match bytes {
                Bytes::Boolean => TAG_BOOLEAN,
                Bytes::Number | Bytes::Raw => TAG_BYTE,
            };
            of_number(kind, value.to_le_bytes())
        }
        NbtTag::Short(value) => of_number(TAG_SHORT, value.to_le_bytes()),
        NbtTag::Int(value) => of_number(TAG_INT, value.to_le_bytes()),
        NbtTag::Long(value) => of_number(TAG_LONG, value.to_le_bytes()),
        NbtTag::Float(value) => of_number(TAG_FLOAT, value.to_le_bytes()),
        NbtTag::Double(value) => of_number(TAG_DOUBLE, value.to_le_bytes()),
        NbtTag::String(value) => of_string(value),
        NbtTag::List(values) => of_sequence(
            TAG_LIST_START,
            values
                .iter()
                .map(|value| of_tag(value, bytes).to_le_bytes()),
            TAG_LIST_END,
        ),
        NbtTag::Compound(map) => of_map(map, bytes),
        NbtTag::ByteArray(values) => of_sequence(
            TAG_BYTE_ARRAY_START,
            values.iter().map(|value| value.to_le_bytes()),
            TAG_BYTE_ARRAY_END,
        ),
        NbtTag::IntArray(values) => of_sequence(
            TAG_INT_ARRAY_START,
            values.iter().map(|value| value.to_le_bytes()),
            TAG_INT_ARRAY_END,
        ),
        NbtTag::LongArray(values) => of_sequence(
            TAG_LONG_ARRAY_START,
            values.iter().map(|value| value.to_le_bytes()),
            TAG_LONG_ARRAY_END,
        ),
    }
}

fn of_number<const N: usize>(kind: u8, value: [u8; N]) -> u32 {
    crc32c::crc32c_append(crc32c::crc32c(&[kind]), &value)
}

/// Java's length and `char`s of the string.
fn of_string(value: &str) -> u32 {
    let units: Vec<u8> = value.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let length = (units.len() / size_of::<u16>()) as u32;
    crc32c::crc32c_append(of_number(TAG_STRING, length.to_le_bytes()), &units)
}

fn of_map(map: &NbtCompound, bytes: Bytes) -> u32 {
    let mut entries: Vec<(u32, u32)> = map
        .child_tags
        .iter()
        .map(|(key, value)| (of_string(key), of_tag(value, bytes.of_field(key))))
        .collect();
    entries.sort_unstable();
    of_sequence(
        TAG_MAP_START,
        entries
            .into_iter()
            .flat_map(|(key, value)| [key.to_le_bytes(), value.to_le_bytes()]),
        TAG_MAP_END,
    )
}

fn of_sequence<const N: usize>(start: u8, values: impl Iterator<Item = [u8; N]>, end: u8) -> u32 {
    let hash = values.fold(crc32c::crc32c(&[start]), |hash, value| {
        crc32c::crc32c_append(hash, &value)
    });
    crc32c::crc32c_append(hash, &[end])
}
