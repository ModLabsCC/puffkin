//! The data plugins keep on items, entities and blocks (Bukkit's persistent data containers).

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};
use soulshale_abi::{Bytes, DataValue, Str, data_type};
use soulshale_plugin_host::api::{Error, Result};

use crate::convert;

/// Where a stack's `custom_data` and a saved entity keep plugin data, as Paper names it.
pub const STACK_ROOT: &str = "PublicBukkitValues";
pub const ENTITY_ROOT: &str = "BukkitValues";

/// Hands `value` to `out`: numbers and arrays little-endian, lists and compounds as SNBT.
pub fn write(value: &NbtTag, out: &mut dyn FnMut(&DataValue)) {
    let (kind, bytes) = match value {
        NbtTag::Byte(v) => (data_type::BYTE, v.to_le_bytes().to_vec()),
        NbtTag::Short(v) => (data_type::SHORT, v.to_le_bytes().to_vec()),
        NbtTag::Int(v) => (data_type::INT, v.to_le_bytes().to_vec()),
        NbtTag::Long(v) => (data_type::LONG, v.to_le_bytes().to_vec()),
        NbtTag::Float(v) => (data_type::FLOAT, v.to_le_bytes().to_vec()),
        NbtTag::Double(v) => (data_type::DOUBLE, v.to_le_bytes().to_vec()),
        NbtTag::ByteArray(v) => (
            data_type::BYTE_ARRAY,
            v.iter().map(|byte| byte.cast_unsigned()).collect(),
        ),
        NbtTag::String(v) => (data_type::STRING, v.as_bytes().to_vec()),
        NbtTag::List(_) => (data_type::LIST, value.to_string().into_bytes()),
        NbtTag::Compound(v) => (data_type::COMPOUND, v.to_string().into_bytes()),
        NbtTag::IntArray(v) => (
            data_type::INT_ARRAY,
            v.iter().flat_map(|int| int.to_le_bytes()).collect(),
        ),
        NbtTag::LongArray(v) => (
            data_type::LONG_ARRAY,
            v.iter().flat_map(|long| long.to_le_bytes()).collect(),
        ),
        NbtTag::End => return,
    };
    out(&DataValue {
        kind,
        bytes: Bytes {
            ptr: bytes.as_ptr(),
            len: bytes.len(),
        },
    });
}

/// The value of a record, valid while the call that brought it runs.
pub fn read(value: &DataValue) -> Result<NbtTag> {
    let bytes = convert::bytes_of(&value.bytes)?;
    let wrong_length = || Error::invalid("a value of the wrong length");
    macro_rules! number {
        ($tag:ident, $type:ty) => {
            NbtTag::$tag(<$type>::from_le_bytes(
                bytes.try_into().map_err(|_| wrong_length())?,
            ))
        };
    }
    macro_rules! array {
        ($tag:ident, $type:ty) => {{
            let (values, []) = bytes.as_chunks() else {
                return Err(wrong_length());
            };
            NbtTag::$tag(values.iter().map(|v| <$type>::from_le_bytes(*v)).collect())
        }};
    }
    let text = || std::str::from_utf8(bytes).map_err(|_| Error::invalid("not UTF-8"));
    Ok(match value.kind {
        data_type::BYTE => number!(Byte, i8),
        data_type::SHORT => number!(Short, i16),
        data_type::INT => number!(Int, i32),
        data_type::LONG => number!(Long, i64),
        data_type::FLOAT => number!(Float, f32),
        data_type::DOUBLE => number!(Double, f64),
        data_type::BYTE_ARRAY => array!(ByteArray, i8),
        data_type::STRING => NbtTag::String(text()?.into()),
        data_type::LIST => match convert::snbt(text()?)? {
            list @ NbtTag::List(_) => list,
            _ => return Err(Error::invalid("not a list")),
        },
        data_type::COMPOUND => NbtTag::Compound(convert::snbt_compound(text()?)?),
        data_type::INT_ARRAY => array!(IntArray, i32),
        data_type::LONG_ARRAY => array!(LongArray, i64),
        _ => return Err(Error::invalid("no such value type")),
    })
}

/// Hands the value of `key` in the container `root` of `holder` to `out`.
pub fn get(
    holder: Option<&NbtCompound>,
    root: &str,
    key: &str,
    out: &mut dyn FnMut(&DataValue),
) -> Result<()> {
    let value = holder
        .and_then(|holder| holder.get_compound(root)?.get(key))
        .ok_or_else(|| Error::not_found("no such value"))?;
    write(value, out);
    Ok(())
}

/// Sets the value of `key` in the container `root` of `holder`, or takes it away.
pub fn set(holder: &mut NbtCompound, root: &str, key: &str, value: Option<NbtTag>) {
    let mut values = holder.get_compound(root).cloned().unwrap_or_default();
    match value {
        Some(value) => {
            values.child_tags.insert(key.into(), value);
        }
        None => {
            values.child_tags.remove(key);
        }
    }
    if values.is_empty() {
        holder.child_tags.remove(root);
    } else {
        holder.put_compound(root, values);
    }
}

pub fn keys(holder: Option<&NbtCompound>, root: &str, out: &mut dyn FnMut(&Str)) {
    if let Some(values) = holder.and_then(|holder| holder.get_compound(root)) {
        values.child_tags.keys().for_each(|key| out(&Str::new(key)));
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn values_have_the_interface_bytes() {
        let mut seen = Vec::new();
        let mut hand = |value: &DataValue| {
            seen.push((
                value.kind,
                convert::bytes_of(&value.bytes).unwrap().to_vec(),
            ));
            assert!(matches!(
                (value.kind, read(value).unwrap()),
                (data_type::INT, NbtTag::Int(-2)) | (data_type::LONG_ARRAY, NbtTag::LongArray(_))
            ));
        };
        write(&NbtTag::Int(-2), &mut hand);
        write(&NbtTag::LongArray([1, 256].into()), &mut hand);
        assert_eq!(
            seen,
            [
                (3, vec![0xfe, 0xff, 0xff, 0xff]),
                (12, vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]),
            ]
        );
    }

    #[test]
    fn an_empty_container_leaves_the_holder() {
        let mut holder = NbtCompound::new();
        set(&mut holder, STACK_ROOT, "a:b", Some(NbtTag::Byte(1)));
        assert!(holder.has(STACK_ROOT));
        set(&mut holder, STACK_ROOT, "a:b", None);
        assert!(holder.is_empty());
    }
}
