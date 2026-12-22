use pumpkin_data::noise_router::{Axis, BinaryOperation, Tiling, UnaryOperation};

use super::{
    chunk_density_function::ChunkSpecificNoiseFunctionComponent,
    chunk_noise_router::ChunkNoiseFunctionComponent,
    density_function::NoiseFunctionComponentRange,
    density_volume::{DensityBuffer, DensityVolume},
    proto_noise_router::{
        DependentProtoNoiseFunctionComponent as Dependent,
        IndependentProtoNoiseFunctionComponent as Independent,
    },
};

/// Far above what `f32` rounding can move a density by.
pub const ROUNDING_MARGIN: f32 = 1.0e-3;

/// Values a density function can take, both ends inclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityRange {
    pub min: f32,
    pub max: f32,
}

impl DensityRange {
    const UNBOUNDED: Self = Self {
        min: f32::NEG_INFINITY,
        max: f32::INFINITY,
    };

    const fn of_constant(value: f32) -> Self {
        Self {
            min: value,
            max: value,
        }
    }

    fn of(component: &impl NoiseFunctionComponentRange) -> Self {
        Self::hull([component.min(), component.max()])
    }

    /// Smallest range holding every value. An undefined value bounds nothing.
    fn hull(values: impl IntoIterator<Item = f32>) -> Self {
        let mut range = Self {
            min: f32::INFINITY,
            max: f32::NEG_INFINITY,
        };
        for value in values {
            if value.is_nan() {
                return Self::UNBOUNDED;
            }
            range.min = range.min.min(value);
            range.max = range.max.max(value);
        }
        range
    }

    fn union(self, other: Self) -> Self {
        Self::hull([self.min, self.max, other.min, other.max])
    }

    fn map(self, f: impl Fn(f32) -> f32) -> Self {
        Self::hull([f(self.min), f(self.max)])
    }

    fn combine(self, other: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        Self::hull([
            f(self.min, other.min),
            f(self.min, other.max),
            f(self.max, other.min),
            f(self.max, other.max),
        ])
    }
}

/// Bounds the last component of the stack over every block of `volume` without sampling 3D
/// noise. Rounding is not accounted for, so compare with [`ROUNDING_MARGIN`].
pub fn density_range(
    stack: &mut [ChunkNoiseFunctionComponent],
    volume: &DensityVolume,
) -> DensityRange {
    let Some((top, stack)) = stack.split_last_mut() else {
        return DensityRange::of_constant(0.0);
    };
    match top {
        ChunkNoiseFunctionComponent::Independent(function) => match function {
            Independent::Gradient(gradient)
                if matches!(gradient.data.axis, Axis::Y)
                    && matches!(gradient.data.tiling, Tiling::ClampToEdge) =>
            {
                DensityRange::hull([
                    gradient.compute(volume.min_block_y),
                    gradient.compute(volume.block_y(volume.size_y - 1)),
                ])
            }
            function => DensityRange::of(*function),
        },
        ChunkNoiseFunctionComponent::Dependent(function) => {
            dependent_range(function, stack, volume)
        }
        ChunkNoiseFunctionComponent::Chunk(function) => match function {
            ChunkSpecificNoiseFunctionComponent::Cache(cache) => {
                density_range(&mut stack[..=cache.input_index], volume)
            }
            ChunkSpecificNoiseFunctionComponent::Interpolated(interpolated) => {
                let volume = interpolated.corner_volume(volume);
                density_range(&mut stack[..=interpolated.input_index], &volume)
            }
            ChunkSpecificNoiseFunctionComponent::Beardifier(beardifier) => {
                if beardifier.affects(volume) {
                    DensityRange::UNBOUNDED
                } else {
                    DensityRange::of_constant(0.0)
                }
            }
        },
        ChunkNoiseFunctionComponent::PassThrough(pass_through) => {
            density_range(&mut stack[..=pass_through.input_index()], volume)
        }
    }
}

fn dependent_range(
    function: &Dependent,
    stack: &mut [ChunkNoiseFunctionComponent],
    volume: &DensityVolume,
) -> DensityRange {
    let mut range = |index: usize| density_range(&mut stack[..=index], volume);
    match function {
        Dependent::Linear(linear) => {
            range(linear.input_index).map(|value| linear.data.apply_density(value))
        }
        Dependent::Clamp(clamp) => {
            range(clamp.input_index).map(|value| clamp.data.apply_density(value))
        }
        Dependent::Unary(unary) => match unary.data.operation {
            // Monotonic, so the ends of the input give the ends of the output.
            UnaryOperation::Cube
            | UnaryOperation::HalfNegative
            | UnaryOperation::QuarterNegative
            | UnaryOperation::Squeeze
            | UnaryOperation::Negate => {
                range(unary.input_index).map(|value| unary.data.apply_density(value))
            }
            _ => DensityRange::of(unary),
        },
        Dependent::Binary(binary) => {
            let operation: fn(f32, f32) -> f32 = match binary.data.operation {
                BinaryOperation::Add => |a, b| a + b,
                BinaryOperation::Sub => |a, b| a - b,
                BinaryOperation::Mul => |a, b| a * b,
                BinaryOperation::Min => f32::min,
                BinaryOperation::Max => f32::max,
                BinaryOperation::Div | BinaryOperation::Pow => return DensityRange::of(binary),
            };
            let first = range(binary.input1_index);
            first.combine(range(binary.input2_index), operation)
        }
        Dependent::Lerp(lerp) => {
            let alpha = range(lerp.alpha_index);
            if alpha.min == alpha.max && (alpha.min == 0.0 || alpha.min == 1.0) {
                return range(if alpha.min == 0.0 {
                    lerp.first_index
                } else {
                    lerp.second_index
                });
            }
            let first = range(lerp.first_index);
            let second = range(lerp.second_index);
            // Linear in each argument, so the extremes are at the corners.
            [alpha.min, alpha.max]
                .map(|alpha| first.combine(second, |a, b| a + alpha * (b - a)))
                .into_iter()
                .reduce(DensityRange::union)
                .unwrap_or(DensityRange::UNBOUNDED)
        }
        Dependent::RangeChoice(choice) => {
            let input = range(choice.input_index);
            let low = choice.data.min_inclusive + ROUNDING_MARGIN;
            let high = choice.data.max_exclusive - ROUNDING_MARGIN;
            if low <= input.min && input.max < high {
                range(choice.when_in_index)
            } else if input.max < choice.data.min_inclusive - ROUNDING_MARGIN
                || choice.data.max_exclusive + ROUNDING_MARGIN <= input.min
            {
                range(choice.when_out_index)
            } else {
                let when_in = range(choice.when_in_index);
                when_in.union(range(choice.when_out_index))
            }
        }
        // Cheap and exact, and the full volume reuses the cached slice.
        Dependent::Slice(slice) if matches!(slice.axis, Axis::Y) => {
            let columns = slice.input_volume(volume);
            let mut values = DensityBuffer::acquire(&columns);
            ChunkNoiseFunctionComponent::sample_volume_from_stack(
                &mut stack[..=slice.input_index],
                &mut values,
                &columns,
            );
            DensityRange::hull(values.iter().copied())
        }
        function => DensityRange::of(function),
    }
}
