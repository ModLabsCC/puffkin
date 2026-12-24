//! Conversions between the layer's values and the server's.

use std::{borrow::Cow, io::Cursor};

use puffkin_command::{snbt::SnbtParser, string_reader::StringReader};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_nbt::{Nbt, compound::NbtCompound, deserializer::NbtReadHelperJava, tag::NbtTag};
use puffkin_util::{
    GameMode,
    math::{position::BlockPos, vector3::Vector3},
    text::TextComponent,
    translation::Locale,
};
use puffkin_world::level::Level;
use soulshale_abi as abi;
use soulshale_plugin_host::{
    NewText, Text,
    api::{self, Error},
};
use uuid::Uuid;

pub const fn uuid(id: abi::Uuid) -> Uuid {
    Uuid::from_u128(id.to_u128())
}

pub const fn abi_uuid(id: Uuid) -> abi::Uuid {
    abi::Uuid::from_u128(id.as_u128())
}

pub fn text(text: Text<'_>) -> TextComponent {
    match text {
        Text::Plain(text) => TextComponent::from_legacy_string(text),
        Text::Json(json) => from_json(json),
    }
}

pub fn new_text(text: &NewText) -> TextComponent {
    match text {
        NewText::Plain(text) => TextComponent::from_legacy_string(text),
        NewText::Json(json) => from_json(json),
    }
}

/// An empty text takes a name away.
pub fn optional_text(value: Text<'_>) -> Option<TextComponent> {
    let (Text::Plain(raw) | Text::Json(raw)) = value;
    (!raw.is_empty()).then(|| text(value))
}

/// A text inside a record.
pub fn raw_text(value: &abi::Text) -> Result<TextComponent, Error> {
    let raw = str_of(&value.text)?;
    Ok(text(if value.format == abi::text_format::JSON {
        Text::Json(raw)
    } else {
        Text::Plain(raw)
    }))
}

/// Like [`raw_text`], none for an empty one.
pub fn raw_optional_text(value: &abi::Text) -> Result<Option<TextComponent>, Error> {
    if str_of(&value.text)?.is_empty() {
        return Ok(None);
    }
    raw_text(value).map(Some)
}

/// A string inside a record, valid while the call that brought it runs.
pub fn str_of(value: &abi::Str) -> Result<&str, Error> {
    // SAFETY: the interface has callers keep a record's strings valid during the call
    let bytes = unsafe { slice(value.ptr, value.len) }?;
    std::str::from_utf8(bytes).map_err(|_| Error::invalid("a text that is not UTF-8"))
}

/// Like [`str_of`] for bytes.
pub fn bytes_of(value: &abi::Bytes) -> Result<&[u8], Error> {
    // SAFETY: the interface has callers keep a record's bytes valid during the call
    unsafe { slice(value.ptr, value.len) }
}

/// Like [`str_of`] for a list.
pub fn items_of<T>(value: &abi::Items<T>) -> Result<&[T], Error> {
    // SAFETY: the interface has callers keep a record's lists valid during the call
    unsafe { slice(value.ptr, value.len) }
}

/// # Safety
/// `ptr` points to `len` values that stay valid for `'a`, unless `len` is 0.
unsafe fn slice<'a, T>(ptr: *const T, len: usize) -> Result<&'a [T], Error> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(Error::invalid("a list without its values"));
    }
    // SAFETY: the caller's promise
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Binary NBT, an uncompressed compound with a name.
pub fn nbt(bytes: &[u8]) -> Result<NbtCompound, Error> {
    if bytes.is_empty() {
        return Ok(NbtCompound::new());
    }
    Nbt::read(&mut NbtReadHelperJava::new(Cursor::new(bytes)))
        .map(|nbt| nbt.root_tag)
        .map_err(|e| Error::invalid(e.to_string()))
}

pub fn nbt_bytes(nbt: NbtCompound) -> Vec<u8> {
    Nbt::new(String::new(), nbt).write().to_vec()
}

pub fn snbt(text: &str) -> Result<NbtTag, Error> {
    SnbtParser::parse_for_commands(&mut StringReader::new(text))
        .map_err(|e| Error::invalid(e.message.get_text()))
}

pub fn snbt_compound(text: &str) -> Result<NbtCompound, Error> {
    match snbt(text)? {
        NbtTag::Compound(compound) => Ok(compound),
        _ => Err(Error::invalid("not a compound")),
    }
}

/// A name with its namespace.
pub fn qualified(name: &str) -> Cow<'_, str> {
    if name.contains(':') {
        name.into()
    } else {
        format!("minecraft:{name}").into()
    }
}

/// The key of a name of the game.
pub fn key(name: &str) -> Result<abi::Key, Error> {
    api::keys::intern(&qualified(name))
}

/// The name of a key without the game's own namespace, as the server's tables have it.
pub fn short_name(key: abi::Key) -> Result<&'static str, Error> {
    let name = api::keys::require(key)?;
    Ok(name.strip_prefix("minecraft:").unwrap_or(name))
}

fn from_json(json: &str) -> TextComponent {
    serde_json::from_str(json).unwrap_or_else(|_| TextComponent::text(json.to_owned()))
}

/// A line of a sign, which the server keeps with `§` codes.
pub fn legacy(line: &serde_json::Value) -> String {
    from_json(&line.to_string()).to_legacy_string(Locale::EnUs)
}

pub fn text_nbt(text: &TextComponent) -> NbtTag {
    NbtTag::Compound(text.to_nbt_compound_for_version(&CURRENT_MC_VERSION))
}

pub fn json(text: &TextComponent) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned())
}

pub const fn vector(v: abi::Vec3) -> Vector3<f64> {
    Vector3::new(v.x, v.y, v.z)
}

pub const fn abi_vec(v: Vector3<f64>) -> abi::Vec3 {
    abi::Vec3 {
        x: v.x,
        y: v.y,
        z: v.z,
    }
}

pub const fn block_pos(pos: abi::BlockPos) -> BlockPos {
    BlockPos::new(pos.x, pos.y, pos.z)
}

/// Both sides number the modes like vanilla.
pub const fn abi_block_pos(pos: BlockPos) -> abi::BlockPos {
    abi::BlockPos {
        x: pos.0.x,
        y: pos.0.y,
        z: pos.0.z,
    }
}

pub const fn abi_game_mode(mode: GameMode) -> u32 {
    mode as u32
}

/// The size a record of the interface states in its first field.
pub fn size_of<T>() -> u32 {
    count(std::mem::size_of::<T>())
}

pub fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The world's folder, relative to the server's.
pub fn dimension_folder(level: &Level) -> String {
    let regions = &level.level_folder.region_folder;
    regions
        .parent()
        .unwrap_or(regions)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_lines_keep_their_colour() {
        let line = serde_json::json!({"text": "Shop", "color": "gold", "bold": true});
        assert_eq!(legacy(&line), "§6§lShop");
        assert_eq!(legacy(&serde_json::json!("")), "");
    }
}
