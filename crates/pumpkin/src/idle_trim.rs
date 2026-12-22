//! Return free pages after a player session on Linux hosts using the system allocator.
use std::time::Duration;

use pumpkin_core::PumpkinServer;

#[derive(Default)]
struct IdleTrim {
    active: bool,
    empty_seconds: u8,
}

impl IdleTrim {
    const fn sample(&mut self, occupied: bool) -> bool {
        if occupied {
            self.active = true;
            self.empty_seconds = 0;
        } else if self.active {
            self.empty_seconds += 1;
            // A second pass covers delayed saves and the final chunk and entity unloads.
            match self.empty_seconds {
                3 => return true,
                15 => {
                    self.active = false;
                    return true;
                }
                _ => {}
            }
        }
        false
    }
}

pub async fn run(server: &PumpkinServer) {
    let mut idle = IdleTrim::default();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if idle.sample(server.server.get_player_count() != 0) {
            let state = server.server.clone();
            let result = tokio::task::spawn_blocking(move || {
                if state.get_player_count() == 0 {
                    // SAFETY: glibc's malloc_trim is thread-safe. It takes only a
                    // padding size and can release only allocator-owned free pages.
                    unsafe { libc::malloc_trim(0) };
                }
            })
            .await;
            if let Err(error) = result {
                tracing::warn!("Idle heap trim failed: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_twice_after_departure_and_cancels_on_rejoin() {
        let mut idle = IdleTrim::default();
        assert!(!(0..60).any(|_| idle.sample(false)));
        assert!(!idle.sample(true));
        assert!(!idle.sample(false));
        assert!(!idle.sample(false));
        assert!(!idle.sample(true));
        let passes: Vec<_> = (1..=300).filter(|_| idle.sample(false)).collect();
        assert_eq!(passes, [3, 15]);
        assert!(!idle.sample(true));
        assert!(!(0..2).any(|_| idle.sample(false)));
        assert!(idle.sample(false));
    }
}
