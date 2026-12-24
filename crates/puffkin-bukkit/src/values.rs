//! The typed values that properties are read and written as.

use soulshale_abi::{Str, Uuid, Value, Vec3, key, value_tag};
use soulshale_plugin_host::api::{Error, Result};

use crate::convert;

pub const NO_VALUE: Value = Value {
    tag: value_tag::NONE,
    i: 0,
    f: 0.0,
    v: Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    },
    uuid: Uuid { hi: 0, lo: 0 },
    key: key::NONE,
    text: Str {
        ptr: std::ptr::null(),
        len: 0,
    },
};

pub fn int(value: impl Into<i64>) -> Value {
    Value {
        tag: value_tag::INT,
        i: value.into(),
        ..NO_VALUE
    }
}

pub fn float(value: impl Into<f64>) -> Value {
    Value {
        tag: value_tag::FLOAT,
        f: value.into(),
        ..NO_VALUE
    }
}

pub fn boolean(value: bool) -> Value {
    Value {
        tag: value_tag::BOOL,
        i: value.into(),
        ..NO_VALUE
    }
}

pub fn id(value: Option<uuid::Uuid>) -> Value {
    Value {
        tag: value_tag::UUID,
        uuid: convert::abi_uuid(value.unwrap_or_default()),
        ..NO_VALUE
    }
}

pub fn as_float(value: &Value) -> Result<f64> {
    match value.tag {
        value_tag::FLOAT => Ok(value.f),
        #[expect(clippy::cast_precision_loss, reason = "game values are far smaller")]
        value_tag::INT | value_tag::BOOL => Ok(value.i as f64),
        _ => Err(Error::invalid("not a number")),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the game keeps these as single floats"
)]
pub fn as_f32(value: &Value) -> Result<f32> {
    as_float(value).map(|value| value as f32)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a number out of range becomes the nearest one"
)]
pub fn as_i32(value: &Value) -> Result<i32> {
    match value.tag {
        value_tag::INT | value_tag::BOOL => {
            i32::try_from(value.i).map_err(|_| Error::invalid("a number out of range"))
        }
        // the layer writes every number of a property as one of these
        value_tag::FLOAT if value.f.fract() == 0.0 => Ok(value.f as i32),
        _ => Err(Error::invalid("not a whole number")),
    }
}

pub fn as_bool(value: &Value) -> Result<bool> {
    as_i32(value).map(|value| value != 0)
}
