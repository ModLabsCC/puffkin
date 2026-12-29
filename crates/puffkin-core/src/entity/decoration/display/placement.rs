use puffkin_util::math::{rot_lerp, vector3::Vector3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub position: Vector3<f64>,
    pub yaw: f32,
    pub pitch: f32,
}

/// Vanilla `LinearInterpolationHandler`, which moves a display on the client. Bedrock always takes
/// the same time, so the server does it there.
#[derive(Default)]
pub struct Placement {
    shown: Option<Place>,
    target: Option<Place>,
    remaining_steps: i32,
}

impl Placement {
    pub const fn shown(&self) -> Option<Place> {
        self.shown
    }

    /// Goes on towards `target`, which a new one takes `steps` ticks to reach.
    pub fn tick(&mut self, target: Place, steps: i32) {
        if self.target != Some(target) {
            self.target = Some(target);
            self.remaining_steps = steps;
        }
        self.shown = Some(match self.shown {
            Some(shown) if self.remaining_steps > 0 => {
                let alpha = 1.0 / f64::from(self.remaining_steps);
                self.remaining_steps -= 1;
                Place {
                    position: shown.position.lerp(&target.position, alpha),
                    yaw: rot_lerp(alpha as f32, shown.yaw, target.yaw),
                    pitch: shown.pitch + alpha as f32 * (target.pitch - shown.pitch),
                }
            }
            _ => target,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_move_takes_the_teleport_duration() {
        let place = |x, yaw| Place {
            position: Vector3::new(x, 0.0, 0.0),
            yaw,
            pitch: 0.0,
        };
        let mut placement = Placement::default();
        let mut tick = |target, steps| {
            placement.tick(target, steps);
            placement.shown().map(|shown| (shown.position.x, shown.yaw))
        };
        assert_eq!(tick(place(0.0, 170.0), 4), Some((0.0, 170.0)));
        // The short way around
        let target = place(4.0, -170.0);
        assert_eq!(tick(target, 4), Some((1.0, 175.0)));
        assert_eq!(tick(target, 4), Some((2.0, 180.0)));
        assert_eq!(tick(target, 4), Some((3.0, 185.0)));
        assert_eq!(tick(target, 4), Some((4.0, 190.0)));
        assert_eq!(tick(place(9.0, 0.0), 0), Some((9.0, 0.0)));
    }
}
