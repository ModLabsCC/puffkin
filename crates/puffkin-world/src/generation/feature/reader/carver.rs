use puffkin_data::carver::{
    CanyonCarverConfig, CanyonShapeConfig, CarverAdditionalConfig, CarverConfig, CaveCarverConfig,
    HeightProvider as CarverHeight, TrapezoidHeightProvider, UniformHeightProvider,
    VeryBiasedToBottomHeightProvider,
};
use puffkin_util::math::float_provider::FloatProvider;
use serde_json::Value;

use super::providers::height_provider;
use super::value::{
    Fields, Read, boolean, float, float_provider, int, int_provider, probability, unknown,
};
use crate::generation::height_provider::HeightProvider;

/// Vanilla's `WorldCarver.DIRECT_CODEC`.
pub fn carver(value: &Value) -> Read<CarverConfig> {
    let fields = Fields::of(value)?;
    let additional = match fields.kind("type")? {
        "cave" => CarverAdditionalConfig::Cave(cave(fields)?),
        "canyon" => CarverAdditionalConfig::Canyon(canyon(fields)?),
        other => return unknown("carver type", other),
    };
    Ok(CarverConfig {
        probability: fields.required("probability", probability)?,
        y: fields.required("y", carver_height)?,
        additional,
    })
}

fn any_float(value: &Value) -> Read<f32> {
    float(f32::MIN..=f32::MAX)(value)
}

fn any_float_provider(value: &Value) -> Read<FloatProvider> {
    float_provider(f32::MIN..=f32::MAX)(value)
}

fn cave(fields: Fields) -> Read<CaveCarverConfig> {
    let floats = |name| fields.required(name, any_float_provider);
    Ok(CaveCarverConfig {
        count: fields.required("count", int_provider(0..=i32::MAX))?,
        horizontal_radius_multiplier: floats("horizontal_radius_multiplier")?,
        vertical_radius_multiplier: floats("vertical_radius_multiplier")?,
        floor_level: fields.required("floor_level", float_provider(-1.0..=1.0))?,
        room_vertical_radius_multiplier: floats("room_vertical_radius_multiplier")?,
        start_vertical_radius_multiplier: fields.or(
            "start_vertical_radius_multiplier",
            FloatProvider::Constant(1.0),
            any_float_provider,
        )?,
        thickness: fields.required("thickness", float_provider(0.0..=f32::MAX))?,
        weird_thickness_bias: fields.or("weird_thickness_bias", false, boolean)?,
    })
}

fn canyon(fields: Fields) -> Read<CanyonCarverConfig> {
    let shape = fields.required("shape", Fields::of)?;
    let floats = |name| shape.required(name, any_float_provider);
    Ok(CanyonCarverConfig {
        vertical_rotation: fields.required("vertical_rotation", any_float_provider)?,
        shape: CanyonShapeConfig {
            distance_factor: floats("distance_factor")?,
            thickness: floats("thickness")?,
            width_smoothness: shape.required("width_smoothness", int(1..=i32::MAX))?,
            horizontal_radius_factor: floats("horizontal_radius_factor")?,
            vertical_radius_default_factor: shape
                .required("vertical_radius_default_factor", any_float)?,
            vertical_radius_center_factor: shape
                .required("vertical_radius_center_factor", any_float)?,
            y_scale: floats("y_scale")?,
        },
    })
}

fn carver_height(value: &Value) -> Read<CarverHeight> {
    Ok(match height_provider(value)? {
        HeightProvider::Uniform(height) => CarverHeight::Uniform(UniformHeightProvider {
            min_inclusive: height.min_inclusive,
            max_inclusive: height.max_inclusive,
        }),
        HeightProvider::Trapezoid(height) => CarverHeight::Trapezoid(TrapezoidHeightProvider {
            min_inclusive: height.min_inclusive,
            max_inclusive: height.max_inclusive,
            plateau: height.plateau,
        }),
        HeightProvider::VeryBiasedToBottom(height) => {
            CarverHeight::VeryBiasedToBottom(VeryBiasedToBottomHeightProvider {
                min_inclusive: height.min_inclusive,
                max_inclusive: height.max_inclusive,
                inner: height.inner,
            })
        }
        HeightProvider::BiasedToBottom(_) | HeightProvider::WeightedList(_) => {
            return Err("carvers don't work with this height provider yet".into());
        }
    })
}
