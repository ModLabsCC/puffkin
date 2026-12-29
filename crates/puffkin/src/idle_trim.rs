//! Keeps the memory of the system allocator low on Linux hosts.
use std::time::Duration;

use puffkin_core::PuffkinServer;
use puffkin_world::chunk_system::schedule::take_retired_chunks;

/// glibc opens up to eight heaps for each CPU of the host. With many players there are hundreds of
/// them, and each keeps its own free memory. Has to run before other threads start.
pub fn limit_heaps() {
    /// With fewer of them, busy threads share a heap and ticks take longer.
    const MAX_HEAPS: i32 = 16;

    if std::env::var_os("MALLOC_ARENA_MAX").is_some() {
        return;
    }
    // SAFETY: mallopt only changes a setting of the allocator, and no other thread uses it yet.
    unsafe { libc::mallopt(libc::M_ARENA_MAX, MAX_HEAPS) };
}

/// Returns free pages after chunk unloads.
#[derive(Default)]
struct UnloadTrim {
    retired: usize,
    quiet: u8,
    cooldown: u8,
}

impl UnloadTrim {
    // Defer while players are exploring. A quiet interval gives the writer
    // time to drain and avoids trimming pages about to be reused.
    fn sample(&mut self, occupied: bool, retired: usize) -> bool {
        if !occupied {
            *self = Self::default();
            return false;
        }
        self.cooldown = self.cooldown.saturating_sub(1);
        self.retired = self.retired.saturating_add(retired);
        self.quiet = if retired == 0 {
            self.quiet.saturating_add(1)
        } else {
            0
        };
        if self.retired >= 128 && self.quiet >= 2 && self.cooldown == 0 {
            self.retired = 0;
            self.cooldown = 10;
            return true;
        }
        false
    }
}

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

pub async fn run(server: &PuffkinServer) -> ! {
    let mut idle = IdleTrim::default();
    let mut unload = UnloadTrim::default();
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let occupied = server.server.get_player_count() != 0;
        let trim_loaded = unload.sample(occupied, take_retired_chunks());
        if idle.sample(occupied) || trim_loaded {
            let state = server.server.clone();
            let result = tokio::task::spawn_blocking(move || {
                if trim_loaded || state.get_player_count() == 0 {
                    // SAFETY: glibc's malloc_trim is thread-safe. It takes only a
                    // padding size and can release only allocator-owned free pages.
                    unsafe { libc::malloc_trim(0) };
                }
            })
            .await;
            if let Err(error) = result {
                tracing::warn!("Heap trim failed: {error}");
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

    #[test]
    fn trims_after_large_unloads_settle_but_never_during_continuous_travel() {
        let mut trim = UnloadTrim::default();
        assert!(!trim.sample(true, 30));
        assert!(!(0..5).any(|_| trim.sample(true, 0)));
        assert!(!(0..20).any(|_| trim.sample(true, 64)));
        assert!(!trim.sample(true, 0));
        assert!(trim.sample(true, 0));
        assert!(!trim.sample(true, 256));
        assert!(!(0..8).any(|_| trim.sample(true, 0)));
        assert!(trim.sample(true, 0));
        assert!(!(0..60).any(|_| trim.sample(true, 0)));
        assert!(!trim.sample(true, 1024));
        assert!(!trim.sample(false, 0));
        assert!(!(0..60).any(|_| trim.sample(true, 0)));
    }
}
