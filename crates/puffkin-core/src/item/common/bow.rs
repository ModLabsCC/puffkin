//! How strong a drawn bow shoots.

/// The maximum number of ticks a bow can be drawn for
pub const USE_DURATION: i32 = 72000;

pub const MAX_DRAW_DURATION: f32 = 20.0;

/// Calculate the power/charge of the bow based on time held
#[must_use]
pub fn get_power_for_time(time_held: i32) -> f32 {
    let mut power = time_held as f32 / MAX_DRAW_DURATION;
    power = (power * power + power * 2.0) / 3.0;
    if power > 1.0 {
        power = 1.0;
    }
    power
}
