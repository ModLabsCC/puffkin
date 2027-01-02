//! Storage and convenience methods for NBT compound tags.

#[cfg(not(feature = "btreemap"))]
pub use std::collections::hash_map::{self as internal_map, HashMap as InternalMap};

#[cfg(feature = "btreemap")]
pub use std::collections::btree_map::{self as internal_map, BTreeMap as InternalMap};

use std::fmt::{Display, Formatter, Write};
use uuid::Uuid;

use crate::deserializer::NbtReadHelper;
use crate::serializer::NbtWriteHelper;
use crate::tag::NbtTag;
use crate::{END_ID, Error, Nbt};

#[macro_export]
/// Creates an [`NbtTag::Compound`](crate::tag::NbtTag::Compound) from key-value pairs.
///
/// The macro also accepts an empty invocation to create an empty compound tag.
macro_rules! nbt_compound_tag {
    { $($key:literal : $tag:expr),+ $(,)* } => {
        {
            let mut compound = NbtCompound::new();
            $( compound.put($key, $tag); )+
            NbtTag::Compound(compound)
        }
    };
    // For empty compounds
    {} => {
        NbtTag::Compound(NbtCompound::new())
    };
}

/// Represents a Compound NBT tag, effectively a hash map.
///
/// At runtime, this uses a `HashMap<String, NbtTag>`, which does not preserve insertion order,
/// just like Minecraft: Java Edition, but it does mean lookups are O(1).
///
/// With the `btreemap` feature (used for codegen), a `BTreeMap` is used,
/// so keys are sorted at insert and iteration is deterministic.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NbtCompound {
    pub child_tags: InternalMap<Box<str>, NbtTag>,
}

impl NbtCompound {
    /// Creates an empty compound.
    #[must_use]
    #[cfg_attr(
        feature = "btreemap",
        expect(
            clippy::missing_const_for_fn,
            reason = "`HashMap` may be used for `InternalMap`, which isn't `const` `new`"
        )
    )]
    pub fn new() -> Self {
        Self {
            child_tags: InternalMap::new(),
        }
    }

    /// Advances a reader past a compound's payload without allocating its tags.
    ///
    /// Returns [`Error::Incomplete`] if EOF is reached before the end tag.
    pub fn skip_content<'a, R: NbtReadHelper<'a>>(reader: &mut R) -> Result<(), Error> {
        Self::skip_content_depth(reader, 0, crate::MAX_ARRAY_LENGTH)
    }

    /// Advances a reader past a compound's payload with depth tracking.
    pub fn skip_content_depth<'a, R: NbtReadHelper<'a>>(
        reader: &mut R,
        depth: usize,
        max_array_length: usize,
    ) -> Result<(), Error> {
        if depth > crate::MAX_NBT_DEPTH {
            return Err(Error::MaxDepthExceeded);
        }

        loop {
            let tag_id = reader.get_u8()?;

            if tag_id == END_ID {
                break;
            }

            reader.skip_string()?;

            // Skip Value
            NbtTag::skip_data_depth(reader, tag_id, depth + 1, max_array_length)?;
        }

        Ok(())
    }

    /// Deserializes a compound payload, starting after the compound's name.
    ///
    /// Returns [`Error::Incomplete`] if EOF is reached before the end tag.
    pub fn deserialize_content<'a, R: NbtReadHelper<'a>>(reader: &mut R) -> Result<Self, Error> {
        Self::deserialize_content_depth(reader, 0, crate::MAX_ARRAY_LENGTH)
    }

    /// Deserializes a compound payload with depth tracking.
    pub fn deserialize_content_depth<'a, R: NbtReadHelper<'a>>(
        reader: &mut R,
        depth: usize,
        max_array_length: usize,
    ) -> Result<Self, Error> {
        if depth > crate::MAX_NBT_DEPTH {
            return Err(Error::MaxDepthExceeded);
        }

        let mut compound = Self::new();

        loop {
            let tag_id = reader.get_u8()?;

            if tag_id == END_ID {
                break;
            }

            let name = reader.get_string()?;
            let tag = NbtTag::deserialize_data_depth(reader, tag_id, depth + 1, max_array_length)?;

            compound.child_tags.insert(name.into(), tag);
        }

        Ok(compound)
    }

    /// Serializes the compound's entries, sorted by name, followed by an end tag. Equal compounds
    /// become equal bytes that way.
    pub fn serialize_content<W: NbtWriteHelper>(self, w: &mut W) -> Result<(), Error> {
        let mut tags: Vec<_> = self.child_tags.into_iter().collect();
        tags.sort_unstable_by(|(name, _), (other, _)| name.cmp(other));
        for (name, tag) in tags {
            w.write_u8(tag.get_type_id())?;
            w.write_string(&name)?;
            tag.serialize_data(w)?;
        }
        w.write_u8(END_ID)?;
        Ok(())
    }

    /// Returns `true` when the compound contains no child tags.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.child_tags.is_empty()
    }

    /// Inserts or replaces a tag for `name`.
    pub fn put(&mut self, name: &str, value: impl Into<NbtTag>) {
        self.child_tags.insert(name.into(), value.into());
    }

    /// Inserts a string tag when `name` is not already present.
    pub fn put_string(&mut self, name: &str, value: String) {
        self.put(name, NbtTag::String(value.into()));
    }

    /// Inserts a list tag when `name` is not already present.
    pub fn put_list(&mut self, name: &str, value: Vec<NbtTag>) {
        self.put(name, NbtTag::List(value));
    }

    /// Inserts a byte tag when `name` is not already present.
    pub fn put_byte(&mut self, name: &str, value: i8) {
        self.put(name, NbtTag::Byte(value));
    }

    /// Inserts a boolean encoded as a byte tag when `name` is not already present.
    pub fn put_bool(&mut self, name: &str, value: bool) {
        self.put(name, NbtTag::Byte(i8::from(value)));
    }

    /// Inserts a short tag when `name` is not already present.
    pub fn put_short(&mut self, name: &str, value: i16) {
        self.put(name, NbtTag::Short(value));
    }

    /// Inserts an integer tag when `name` is not already present.
    pub fn put_int(&mut self, name: &str, value: i32) {
        self.put(name, NbtTag::Int(value));
    }
    /// Inserts a long tag when `name` is not already present.
    pub fn put_long(&mut self, name: &str, value: i64) {
        self.put(name, NbtTag::Long(value));
    }

    /// Inserts a float tag when `name` is not already present.
    pub fn put_float(&mut self, name: &str, value: f32) {
        self.put(name, NbtTag::Float(value));
    }

    /// Inserts a double tag when `name` is not already present.
    pub fn put_double(&mut self, name: &str, value: f64) {
        self.put(name, NbtTag::Double(value));
    }

    /// Inserts a compound tag when `name` is not already present.
    pub fn put_compound(&mut self, name: &str, value: Self) {
        self.put(name, NbtTag::Compound(value));
    }

    /// Stores a UUID as a 4-element int array, most significant bits first
    /// (the vanilla `UUID` layout).
    pub fn put_uuid(&mut self, name: &str, value: Uuid) {
        self.put(name, NbtTag::uuid(value));
    }

    /// Copies `other`'s tags into this compound, merging nested compounds (vanilla `CompoundTag.merge`).
    pub fn merge(&mut self, other: &Self) {
        for (name, tag) in &other.child_tags {
            match (tag, self.child_tags.get_mut(name)) {
                (NbtTag::Compound(from), Some(NbtTag::Compound(into))) => into.merge(from),
                _ => {
                    self.child_tags.insert(name.clone(), tag.clone());
                }
            }
        }
    }

    /// Returns the named byte value, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_byte(&self, name: &str) -> Option<i8> {
        self.get(name).and_then(super::tag::NbtTag::extract_byte)
    }

    /// Reads any numeric tag using vanilla's `NumericTag.byteValue`.
    #[must_use]
    pub fn get_numeric_byte(&self, name: &str) -> Option<i8> {
        match self.get(name)? {
            NbtTag::Float(value) => Some(value.floor() as i8),
            NbtTag::Double(value) => Some(value.floor() as i8),
            tag => tag.as_numeric_int().map(|value| value as i8),
        }
    }

    /// Returns the named tag.
    #[inline]
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&NbtTag> {
        self.child_tags.get(name)
    }

    /// Returns whether the compound contains `name`.
    #[inline]
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.child_tags.contains_key(name)
    }

    /// Returns the named short value, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_short(&self, name: &str) -> Option<i16> {
        self.get(name).and_then(super::tag::NbtTag::extract_short)
    }

    /// Returns any named numeric value as a short
    #[must_use]
    pub fn get_numeric_short(&self, name: &str) -> Option<i16> {
        self.get(name)
            .and_then(super::tag::NbtTag::as_numeric_short)
    }

    /// Returns any named numeric value as an int
    #[must_use]
    pub fn get_numeric_int(&self, name: &str) -> Option<i32> {
        self.get(name).and_then(super::tag::NbtTag::as_numeric_int)
    }

    /// Returns the named integer value, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_int(&self, name: &str) -> Option<i32> {
        self.get(name).and_then(super::tag::NbtTag::extract_int)
    }

    /// Returns any named numeric value as a long.
    #[must_use]
    pub fn get_numeric_long(&self, name: &str) -> Option<i64> {
        self.get(name).and_then(super::tag::NbtTag::as_numeric_long)
    }

    /// Returns the named long value, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_long(&self, name: &str) -> Option<i64> {
        self.get(name).and_then(super::tag::NbtTag::extract_long)
    }

    /// Returns the named float value, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_float(&self, name: &str) -> Option<f32> {
        self.get(name).and_then(super::tag::NbtTag::extract_float)
    }

    /// Returns any named numeric value as a float
    #[must_use]
    pub fn get_numeric_float(&self, name: &str) -> Option<f32> {
        self.get(name)
            .and_then(super::tag::NbtTag::as_numeric_float)
    }

    /// Returns any named numeric value as a double
    #[must_use]
    pub fn get_numeric_double(&self, name: &str) -> Option<f64> {
        self.get(name)
            .and_then(super::tag::NbtTag::as_numeric_double)
    }

    /// Returns the named double value, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_double(&self, name: &str) -> Option<f64> {
        self.get(name).and_then(super::tag::NbtTag::extract_double)
    }

    /// Returns the named byte as a boolean, where zero is `false`.
    #[must_use]
    pub fn get_bool(&self, name: &str) -> Option<bool> {
        self.get(name).and_then(super::tag::NbtTag::extract_bool)
    }

    /// Returns the named string, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_string(&self, name: &str) -> Option<&str> {
        self.get(name).and_then(|tag| tag.extract_string())
    }

    /// Returns the named list, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_list(&self, name: &str) -> Option<&[NbtTag]> {
        self.get(name).and_then(|tag| tag.extract_list())
    }

    /// Returns the named compound, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_compound(&self, name: &str) -> Option<&Self> {
        self.get(name).and_then(|tag| tag.extract_compound())
    }

    /// Returns the named byte array, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_byte_array(&self, name: &str) -> Option<&[i8]> {
        self.get(name).and_then(|tag| tag.extract_byte_array())
    }

    /// Returns the named integer array, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_int_array(&self, name: &str) -> Option<&[i32]> {
        self.get(name).and_then(|tag| tag.extract_int_array())
    }

    /// Returns the named long array, or `None` if the tag is absent or has another type.
    #[must_use]
    pub fn get_long_array(&self, name: &str) -> Option<&[i64]> {
        self.get(name).and_then(|tag| tag.extract_long_array())
    }

    /// Reads a UUID stored as a 4-element int array, most significant bits
    /// first (the vanilla `UUID` layout written by [`Self::put_uuid`]).
    #[must_use]
    pub fn get_uuid(&self, name: &str) -> Option<Uuid> {
        self.get(name).and_then(NbtTag::extract_uuid)
    }
}

impl From<Nbt> for NbtCompound {
    fn from(value: Nbt) -> Self {
        value.root_tag
    }
}

impl FromIterator<(String, NbtTag)> for NbtCompound {
    fn from_iter<T: IntoIterator<Item = (String, NbtTag)>>(iter: T) -> Self {
        let mut compound = Self::new();
        for (key, value) in iter {
            compound.put(&key, value);
        }
        compound
    }
}

impl FromIterator<(Box<str>, NbtTag)> for NbtCompound {
    fn from_iter<T: IntoIterator<Item = (Box<str>, NbtTag)>>(iter: T) -> Self {
        let mut compound = Self::new();
        for (key, value) in iter {
            compound.child_tags.insert(key, value);
        }
        compound
    }
}

impl IntoIterator for NbtCompound {
    type Item = (Box<str>, NbtTag);
    type IntoIter = internal_map::IntoIter<Box<str>, NbtTag>;

    fn into_iter(self) -> Self::IntoIter {
        self.child_tags.into_iter()
    }
}

impl Extend<(String, NbtTag)> for NbtCompound {
    fn extend<T: IntoIterator<Item = (String, NbtTag)>>(&mut self, iter: T) {
        for (key, value) in iter {
            self.put(&key, value);
        }
    }
}

impl Extend<(Box<str>, NbtTag)> for NbtCompound {
    fn extend<T: IntoIterator<Item = (Box<str>, NbtTag)>>(&mut self, iter: T) {
        self.child_tags.extend(iter);
    }
}

// Rust's AsRef is currently not reflexive so we need to implement it manually
impl AsRef<Self> for NbtCompound {
    fn as_ref(&self) -> &Self {
        self
    }
}

impl From<NbtCompound> for NbtTag {
    fn from(value: NbtCompound) -> Self {
        Self::Compound(value)
    }
}

/// Whether SNBT has a key without quotes, vanilla's `StringTagVisitor.UNQUOTED_KEY_MATCH`.
fn is_unquoted_key(key: &str) -> bool {
    !key.eq_ignore_ascii_case("true")
        && !key.eq_ignore_ascii_case("false")
        && key.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '.' | '_'))
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// SNBT display implementation for `NbtCompound`
impl Display for NbtCompound {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str("{")?;
        for (i, (key, value)) in self.child_tags.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            if is_unquoted_key(key) {
                write!(f, "{key}: {value}")?;
            } else {
                write!(f, "{}: {value}", quote_and_escape(key))?;
            }
        }
        f.write_str("}")
    }
}

/// Quotes and escapes a string for SNBT, like vanilla's `StringTag.quoteAndEscape`.
#[must_use]
pub fn quote_and_escape(input: &str) -> String {
    // The first quote inside the text decides which one surrounds it.
    let quote = match input.chars().find(|c| matches!(c, '"' | '\'')) {
        Some('"') => '\'',
        _ => '"',
    };
    let mut result = String::with_capacity(input.len() + 2);
    result.push(quote);
    for c in input.chars() {
        match c {
            '\\' => result.push_str("\\\\"),
            '\u{08}' => result.push_str("\\b"),
            '\t' => result.push_str("\\t"),
            '\n' => result.push_str("\\n"),
            '\u{0C}' => result.push_str("\\f"),
            '\r' => result.push_str("\\r"),
            c if c < ' ' => {
                let _ = write!(result, "\\x{:02X}", c as u32);
            }
            c => {
                if c == quote {
                    result.push('\\');
                }
                result.push(c);
            }
        }
    }
    result.push(quote);
    result
}

impl Display for NbtTag {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::End => Ok(()),
            Self::Byte(v) => write!(f, "{v}b"),
            Self::Short(v) => write!(f, "{v}s"),
            Self::Int(v) => write!(f, "{v}"),
            Self::Long(v) => write!(f, "{v}L"),
            Self::Float(v) => write!(f, "{v}f"),
            Self::Double(v) => write!(f, "{v}d"),
            Self::String(v) => f.write_str(&quote_and_escape(v)),
            Self::Compound(v) => write!(f, "{v}"),
            Self::ByteArray(v) => {
                f.write_str("[B;")?;
                for (i, byte) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, " {byte}b")?;
                }
                f.write_str("]")
            }
            Self::List(v) => {
                f.write_str("[")?;
                for (i, tag) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{tag}")?;
                }
                f.write_str("]")
            }
            Self::IntArray(v) => {
                f.write_str("[I;")?;
                for (i, int) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, " {int}")?;
                }
                f.write_str("]")
            }
            Self::LongArray(v) => {
                f.write_str("[L;")?;
                for (i, long) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    write!(f, " {long}L")?;
                }
                f.write_str("]")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::NbtCompound;
    use crate::tag::NbtTag;
    use uuid::Uuid;

    #[test]
    fn snbt_strings_are_quoted_like_vanilla() {
        for (input, expected) in [
            ("plain", r#""plain""#),
            (r"back\slash", r#""back\\slash""#),
            (r#"say "hi", it's me"#, r#"'say "hi", it\'s me'"#),
            (r#"it's "me""#, r#""it's \"me\"""#),
            ("\n\t\u{08}\u{0C}\r\0\u{1b}", r#""\n\t\b\f\r\x00\x1B""#),
        ] {
            assert_eq!(NbtTag::String(input.into()).to_string(), expected);
        }
    }

    #[test]
    fn equal_compounds_are_written_the_same() {
        use crate::serializer::NbtWriteHelperJava;

        let write = |names: &[&str]| {
            let mut compound = NbtCompound::new();
            for name in names {
                let mut inner = NbtCompound::new();
                for name in names {
                    inner.put_int(name, 1);
                }
                compound.put_compound(name, inner);
            }
            let mut bytes = Vec::new();
            let written = compound.serialize_content(&mut NbtWriteHelperJava::new(&mut bytes));
            written.unwrap();
            bytes
        };
        let names = ["lore", "item_name", "rarity", "tooltip_style", "id", "a"];
        let mut reversed = names;
        reversed.reverse();
        assert_eq!(write(&names), write(&reversed));
    }

    /// Requires an explicit end tag at each compound level in both NBT formats.
    #[test]
    fn compound_boundaries_require_end_tags() {
        use crate::deserializer::{NbtReadHelper, NbtReadHelperBedrock, NbtReadHelperJava};
        use crate::{BYTE_ID, COMPOUND_ID, END_ID, Error};
        use std::io::{Cursor, ErrorKind};

        // Empty, one-byte field, and nested empty compound payloads.
        for (java, bedrock) in [
            (vec![END_ID], vec![END_ID]),
            (
                vec![BYTE_ID, 0, 1, b'x', 7, END_ID],
                vec![BYTE_ID, 1, b'x', 7, END_ID],
            ),
            (
                vec![COMPOUND_ID, 0, 1, b'a', END_ID, END_ID],
                vec![COMPOUND_ID, 1, b'a', END_ID, END_ID],
            ),
        ] {
            for (is_java, payload) in [(true, java), (false, bedrock)] {
                for skip in [false, true] {
                    let mut complete = payload.clone();
                    complete.push(42);
                    let mut cursor = Cursor::new(complete.as_slice());
                    let result = if is_java {
                        let mut reader = NbtReadHelperJava::new(&mut cursor);
                        if skip {
                            NbtCompound::skip_content(&mut reader)
                        } else {
                            NbtCompound::deserialize_content(&mut reader).map(|_| ())
                        }
                    } else {
                        let mut reader = NbtReadHelperBedrock::new(&mut cursor);
                        if skip {
                            NbtCompound::skip_content(&mut reader)
                        } else {
                            NbtCompound::deserialize_content(&mut reader).map(|_| ())
                        }
                    };
                    result.unwrap();
                    assert_eq!(cursor.position(), payload.len() as u64);
                    assert_eq!(NbtReadHelperJava::new(&mut cursor).get_u8().unwrap(), 42);

                    // Every prefix is incomplete, including a missing inner or outer End.
                    for end in 0..payload.len() {
                        let mut cursor = Cursor::new(&payload[..end]);
                        let result = if is_java {
                            let mut reader = NbtReadHelperJava::new(&mut cursor);
                            if skip {
                                NbtCompound::skip_content(&mut reader)
                            } else {
                                NbtCompound::deserialize_content(&mut reader).map(|_| ())
                            }
                        } else {
                            let mut reader = NbtReadHelperBedrock::new(&mut cursor);
                            if skip {
                                NbtCompound::skip_content(&mut reader)
                            } else {
                                NbtCompound::deserialize_content(&mut reader).map(|_| ())
                            }
                        };
                        assert!(
                            matches!(result, Err(Error::Incomplete(error))
                            if error.kind() == ErrorKind::UnexpectedEof),
                            "java={is_java}, skip={skip}, prefix={end}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn snbt_quotes_keys_like_vanilla() {
        for (key, expected) in [
            ("Air", "{Air: 1b}"),
            ("a.b_c+1-d", "{a.b_c+1-d: 1b}"),
            ("minecraft:lock", r#"{"minecraft:lock": 1b}"#),
            ("1st", r#"{"1st": 1b}"#),
            ("True", r#"{"True": 1b}"#),
            ("", r#"{"": 1b}"#),
        ] {
            let mut nbt = NbtCompound::new();
            nbt.put_byte(key, 1);
            assert_eq!(nbt.to_string(), expected);
        }
    }

    #[test]
    fn numeric_short_saturates_floating_point_tags() {
        let mut nbt = NbtCompound::new();
        nbt.put_float("high", 32_768.0);
        nbt.put_double("low", -32_768.5);
        nbt.put_int("integer", 32_768);

        assert_eq!(nbt.get_numeric_short("high"), Some(i16::MAX));
        assert_eq!(nbt.get_numeric_short("low"), Some(i16::MIN));
        assert_eq!(nbt.get_numeric_short("integer"), Some(i16::MIN));
    }

    #[test]
    fn uuid_int_array_round_trip() {
        let original = Uuid::from_u128(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        let mut nbt = NbtCompound::new();
        nbt.put_uuid("UUID", original);
        assert_eq!(nbt.get_uuid("UUID"), Some(original));

        // Missing or malformed entries fall back to None.
        assert_eq!(nbt.get_uuid("missing"), None);
        let mut short = NbtCompound::new();
        short.put("UUID", crate::tag::NbtTag::IntArray(vec![1, 2, 3]));
        assert_eq!(short.get_uuid("UUID"), None);
    }
}
