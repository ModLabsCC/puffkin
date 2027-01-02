/// Vanilla `LivingEntity.SwingState`, without the parts only the client needs.
#[derive(Default)]
pub struct SwingState {
    current: Option<Swing>,
}

struct Swing {
    duration_ticks: i32,
    ticks: i32,
}

impl SwingState {
    pub(super) const fn is_swinging(&self) -> bool {
        self.current.is_some()
    }

    /// Starts a swing unless the current one is still in its first half.
    pub(super) const fn start_if_able(&mut self, duration_ticks: i32) -> bool {
        if let Some(swing) = &self.current
            && swing.ticks > 0
            && swing.ticks <= swing.duration_ticks / 2
        {
            return false;
        }
        self.current = Some(Swing {
            duration_ticks,
            ticks: 0,
        });
        true
    }

    pub(super) const fn tick(&mut self) {
        if let Some(swing) = &mut self.current {
            if swing.ticks > swing.duration_ticks {
                self.current = None;
            } else {
                swing.ticks += 1;
            }
        }
    }
}
