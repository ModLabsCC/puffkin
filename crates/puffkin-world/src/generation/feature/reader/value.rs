//! Reads single values out of JSON, with the limits that vanilla's codecs set.

use std::fmt::Display;
use std::ops::RangeInclusive;

use puffkin_data::loaded_tags::HolderSet;
use puffkin_data::tag::RegistryKey;
use puffkin_data::{Block, BlockState, Property, PropertyKey};
use puffkin_util::math::float_provider::{FloatProvider, NormalFloatProvider};
use puffkin_util::math::int_provider::{IntProvider, NormalIntProvider};
use puffkin_util::math::pool::Weighted;
use puffkin_util::math::position::BlockPos;
use puffkin_util::math::vector3::Vector3;
use serde::Deserialize;
use serde_json::{Map, Value};

/// What was read, or what is wrong with the value and where.
pub type Read<T> = Result<T, String>;

pub const PROBABILITY: RangeInclusive<f32> = 0.0..=1.0;

/// The fields of a JSON object.
#[derive(Clone, Copy)]
pub struct Fields<'a>(&'a Map<String, Value>);

impl<'a> Fields<'a> {
    pub fn of(value: &'a Value) -> Read<Self> {
        value
            .as_object()
            .map(Self)
            .ok_or_else(|| format!("expected an object, but got {value}"))
    }

    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&'a String, &'a Value)> + use<'a> {
        self.0.iter()
    }

    pub fn required<T>(&self, name: &str, read: impl FnOnce(&'a Value) -> Read<T>) -> Read<T> {
        self.optional(name, read)?
            .ok_or_else(|| format!("{name} is missing"))
    }

    pub fn optional<T>(
        &self,
        name: &str,
        read: impl FnOnce(&'a Value) -> Read<T>,
    ) -> Read<Option<T>> {
        self.0
            .get(name)
            .map(|value| read(value).map_err(within(name)))
            .transpose()
    }

    pub fn or<T>(
        &self,
        name: &str,
        default: T,
        read: impl FnOnce(&'a Value) -> Read<T>,
    ) -> Read<T> {
        Ok(self.optional(name, read)?.unwrap_or(default))
    }

    /// The registry entry in `name`, without `minecraft:`.
    pub fn kind(&self, name: &str) -> Read<&'a str> {
        self.required(name, string).map(strip_namespace)
    }
}

/// Adds where an error is to it.
pub fn within(place: impl Display) -> impl FnOnce(String) -> String {
    move |error| format!("{place}: {error}")
}

#[must_use]
pub fn strip_namespace(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

pub fn unknown<T>(what: &str, name: &str) -> Read<T> {
    Err(format!("unknown {what} {name}"))
}

/// Anything that has the same form in JSON as in vanilla.
pub fn parsed<'a, T: Deserialize<'a>>(value: &'a Value) -> Read<T> {
    T::deserialize(value).map_err(|error| error.to_string())
}

pub fn string(value: &Value) -> Read<&str> {
    parsed(value)
}

pub fn boolean(value: &Value) -> Read<bool> {
    parsed(value)
}

fn in_range<T: PartialOrd + Display>(value: T, range: &RangeInclusive<T>) -> Read<T> {
    if range.contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "expected a value from {} to {}, but got {value}",
            range.start(),
            range.end()
        ))
    }
}

pub fn int(range: RangeInclusive<i32>) -> impl Fn(&Value) -> Read<i32> {
    move |value| in_range(parsed(value)?, &range)
}

pub fn any_int(value: &Value) -> Read<i32> {
    parsed(value)
}

pub fn byte(range: RangeInclusive<u8>) -> impl Fn(&Value) -> Read<u8> {
    move |value| in_range(parsed(value)?, &range)
}

pub fn float(range: RangeInclusive<f32>) -> impl Fn(&Value) -> Read<f32> {
    move |value| in_range(parsed(value)?, &range)
}

pub fn probability(value: &Value) -> Read<f32> {
    in_range(parsed(value)?, &PROBABILITY)
}

pub fn double(range: RangeInclusive<f64>) -> impl Fn(&Value) -> Read<f64> {
    move |value| in_range(parsed(value)?, &range)
}

pub fn list<T>(value: &Value, read: impl Fn(&Value) -> Read<T>) -> Read<Vec<T>> {
    value
        .as_array()
        .ok_or_else(|| format!("expected a list, but got {value}"))?
        .iter()
        .enumerate()
        .map(|(index, entry)| read(entry).map_err(within(index)))
        .collect()
}

pub fn non_empty_list<T>(value: &Value, read: impl Fn(&Value) -> Read<T>) -> Read<Vec<T>> {
    let entries = list(value, read)?;
    if entries.is_empty() {
        return Err("must not be empty".into());
    }
    Ok(entries)
}

/// Vanilla's `WeightedList.nonEmptyCodec`.
pub fn weighted_list<T>(value: &Value, read: impl Fn(&Value) -> Read<T>) -> Read<Vec<Weighted<T>>> {
    let entries = list(value, |entry| {
        let fields = Fields::of(entry)?;
        Ok(Weighted {
            data: fields.required("data", &read)?,
            weight: fields.required("weight", int(0..=i32::MAX))?,
        })
    })?;
    check_weights(entries.iter().map(|entry| entry.weight))?;
    Ok(entries)
}

fn check_weights(mut weights: impl Iterator<Item = i32>) -> Read<()> {
    let total = weights.try_fold(0i32, i32::checked_add);
    match total {
        Some(1..) => Ok(()),
        _ => Err("the sum of the weights must be from 1 to 2147483647".into()),
    }
}

pub fn int_provider(range: RangeInclusive<i32>) -> impl Fn(&Value) -> Read<IntProvider> {
    move |value| {
        let provider = parsed(value)?;
        check_int_provider(&provider)?;
        in_range(provider.get_min(), &range)?;
        in_range(provider.get_max(), &range)?;
        Ok(provider)
    }
}

fn check_int_provider(provider: &IntProvider) -> Read<()> {
    match provider {
        IntProvider::Object(NormalIntProvider::WeightedList(list)) => {
            check_weights(list.distribution.iter().map(|entry| entry.weight))?;
            for entry in &list.distribution {
                check_int_provider(&entry.data)?;
            }
        }
        IntProvider::Object(NormalIntProvider::Clamped(clamped)) => {
            check_int_provider(&clamped.source)?;
            check_bounds(clamped.min_inclusive, clamped.max_inclusive)?;
        }
        IntProvider::Object(NormalIntProvider::Trapezoid(trapezoid)) => {
            check_bounds(trapezoid.min_inclusive, trapezoid.max_inclusive)?;
            let span = i64::from(trapezoid.max_inclusive) - i64::from(trapezoid.min_inclusive);
            if i64::from(trapezoid.plateau) > span {
                return Err("the plateau can at most be the full span".into());
            }
        }
        IntProvider::Object(_) | IntProvider::Constant(_) => {
            check_bounds(provider.get_min(), provider.get_max())?;
        }
    }
    Ok(())
}

pub fn float_provider(range: RangeInclusive<f32>) -> impl Fn(&Value) -> Read<FloatProvider> {
    move |value| {
        let provider: FloatProvider = parsed(value)?;
        check_bounds(provider.get_min(), provider.get_max())?;
        if matches!(
            provider,
            FloatProvider::Object(NormalFloatProvider::Uniform(_))
        ) && provider.get_min() >= provider.get_max()
        {
            return Err("the maximum must be larger than the minimum".into());
        }
        in_range(provider.get_min(), &range)?;
        in_range(provider.get_max(), &range)?;
        Ok(provider)
    }
}

fn check_bounds<T: Copy + PartialOrd + Display>(min: T, max: T) -> Read<()> {
    if min > max {
        return Err(format!(
            "the minimum {min} is larger than the maximum {max}"
        ));
    }
    Ok(())
}

pub fn block(value: &Value) -> Read<&'static Block> {
    let name = string(value)?;
    Block::from_name(name).map_or_else(|| unknown("block", name), Ok)
}

/// Vanilla's `BlockState.CODEC`: a name for the default state, otherwise `{id, properties}`.
pub fn block_state(value: &Value) -> Read<&'static BlockState> {
    if value.is_string() {
        return Ok(block(value)?.default_state);
    }
    let fields = Fields::of(value)?;
    let block = fields.required("id", block)?;
    let state = fields.or("properties", block.default_state.id, |properties| {
        Fields::of(properties)?
            .iter()
            .try_fold(block.default_state.id, |state, (name, value)| {
                let value = string(value).map_err(within(name))?;
                PropertyKey::from_str(name)
                    .and_then(|key| Property::from_key_value_str(key, value))
                    .and_then(|property| block.with_property(state, property))
                    .ok_or_else(|| format!("{} can't have {name}={value}", block.name))
            })
    })?;
    Ok(BlockState::from_id(state))
}

pub fn block_states(value: &Value) -> Read<Vec<&'static BlockState>> {
    non_empty_list(value, block_state)
}

pub fn blocks(value: &Value) -> Read<HolderSet> {
    holder_set(value, RegistryKey::Block, |name| {
        Block::from_name(name).map(|block| block.id.as_u16())
    })
}

/// Vanilla's `RegistryCodecs.holderSet`: a tag, one entry or a list of entries.
pub fn holder_set(
    value: &Value,
    registry: RegistryKey,
    id: impl Fn(&str) -> Option<u16>,
) -> Read<HolderSet> {
    if let Some(tag) = value.as_str().and_then(|name| name.strip_prefix('#')) {
        return Ok(HolderSet::tag(registry, tag));
    }
    let ids = one_or_more(value, |entry| {
        let name = string(entry)?;
        id(name).ok_or_else(|| format!("unknown entry {name}"))
    })?;
    Ok(HolderSet::Direct(ids.leak()))
}

/// A tag's name as in vanilla's `TagKey.codec`, without `#`.
pub fn block_tag(value: &Value) -> Read<HolderSet> {
    string(value).map(|name| HolderSet::tag(RegistryKey::Block, name))
}

pub fn one_or_more<T>(value: &Value, read: impl Fn(&Value) -> Read<T>) -> Read<Vec<T>> {
    if value.is_array() {
        list(value, read)
    } else {
        Ok(vec![read(value)?])
    }
}

pub fn vector(value: &Value) -> Read<Vector3<i32>> {
    let [x, y, z] = parsed(value)?;
    Ok(Vector3::new(x, y, z))
}

pub fn block_pos(value: &Value) -> Read<BlockPos> {
    vector(value).map(BlockPos)
}

/// The highest offset from a feature's position, as in vanilla's `Vec3i.offsetCodec(16)`.
const MAX_OFFSET: i32 = 16;

pub fn offset(value: &Value) -> Read<Vector3<i32>> {
    let offset = vector(value)?;
    for axis in [offset.x, offset.y, offset.z] {
        in_range(axis, &(-MAX_OFFSET..=MAX_OFFSET))?;
    }
    Ok(offset)
}

/// A name that lives as long as the server.
pub fn leaked_name(value: &Value) -> Read<&'static str> {
    string(value).map(|name| &*name.to_owned().leak())
}
