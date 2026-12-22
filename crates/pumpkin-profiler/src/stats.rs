//! Tick history and process usage that are always recorded.

use std::collections::VecDeque;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::now_ns;
use crate::os;
use crate::scope::{Phase, PhaseTotals, WorldId};

/// Ticks kept: 15 minutes at 20 TPS.
const TICK_HISTORY: usize = 15 * 60 * 20;
const SLOWEST_TICKS: usize = 10;

#[derive(Clone, Copy)]
struct Tick {
    ended_ns: u64,
    duration_ns: u64,
}

/// One phase's share of a slow tick.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseTime {
    pub world: String,
    pub phase: String,
    pub ms: f64,
}

/// A slow tick and where its time went.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SlowTick {
    pub tick: i64,
    /// Seconds between the end of the tick and the report.
    pub seconds_ago: f64,
    pub ms: f64,
    pub phases: Vec<PhaseTime>,
}

#[derive(Clone)]
struct SlowTickRecord {
    tick: i64,
    ended_ns: u64,
    duration_ns: u64,
    phases: Vec<(WorldId, Phase, u64)>,
}

/// Tick durations over a window, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TickSummary {
    pub ticks: usize,
    /// Ticks that finished per second of wall time.
    pub tps: f64,
    pub mean_ms: f64,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
}

/// Records every tick of one server.
#[derive(Clone)]
pub struct TickHistory {
    started_ns: u64,
    ticks: VecDeque<Tick>,
    totals: PhaseTotals,
    slowest: Vec<SlowTickRecord>,
}

impl Default for TickHistory {
    fn default() -> Self {
        Self {
            started_ns: now_ns(),
            ticks: VecDeque::new(),
            totals: PhaseTotals::now(),
            slowest: Vec::new(),
        }
    }
}

impl TickHistory {
    /// Call at the end of a tick.
    pub fn record(&mut self, tick: i64, duration: Duration) {
        self.record_at(tick, now_ns(), duration.as_nanos() as u64);
    }

    fn record_at(&mut self, tick: i64, ended_ns: u64, duration_ns: u64) {
        if self.ticks.is_empty() {
            self.started_ns = ended_ns.saturating_sub(duration_ns);
        }
        if self.ticks.len() == TICK_HISTORY
            && let Some(oldest) = self.ticks.pop_front()
        {
            // A sprint fills the history in seconds, so it no longer covers a long window.
            self.started_ns = oldest.ended_ns;
        }
        self.ticks.push_back(Tick {
            ended_ns,
            duration_ns,
        });

        let totals = PhaseTotals::now();
        let is_slow = self.slowest.len() < SLOWEST_TICKS
            || self
                .slowest
                .last()
                .is_some_and(|slowest| duration_ns > slowest.duration_ns);
        if is_slow {
            self.slowest.truncate(SLOWEST_TICKS - 1);
            let mut phases: Vec<_> = totals.since(&self.totals).collect();
            phases.sort_unstable_by_key(|(.., nanos)| std::cmp::Reverse(*nanos));
            let position = self
                .slowest
                .partition_point(|slow| slow.duration_ns >= duration_ns);
            self.slowest.insert(
                position,
                SlowTickRecord {
                    tick,
                    ended_ns,
                    duration_ns,
                    phases,
                },
            );
        }
        self.totals = totals;
    }

    /// Forgets the slowest ticks, so a capture reports only its own.
    pub fn reset_slowest(&mut self) {
        self.slowest.clear();
    }

    #[must_use]
    pub fn slowest(&self) -> Vec<SlowTick> {
        let now = now_ns();
        self.slowest
            .iter()
            .map(|slow| SlowTick {
                tick: slow.tick,
                seconds_ago: now.saturating_sub(slow.ended_ns) as f64 / 1e9,
                ms: slow.duration_ns as f64 / 1e6,
                phases: slow
                    .phases
                    .iter()
                    .map(|(world, phase, nanos)| PhaseTime {
                        world: world.name(),
                        phase: phase.name().to_owned(),
                        ms: *nanos as f64 / 1e6,
                    })
                    .collect(),
            })
            .collect()
    }

    /// Summarizes the ticks that ended within the last `window`.
    #[must_use]
    pub fn summary(&self, window: Duration) -> TickSummary {
        let now = now_ns();
        self.summary_between(now.saturating_sub(window.as_nanos() as u64), now)
    }

    /// Summarizes the ticks that ended after `from_ns` and up to `to_ns`.
    #[must_use]
    pub fn summary_between(&self, from_ns: u64, to_ns: u64) -> TickSummary {
        let mut durations: Vec<u64> = self
            .ticks
            .iter()
            .rev()
            .skip_while(|tick| tick.ended_ns > to_ns)
            .take_while(|tick| tick.ended_ns > from_ns)
            .map(|tick| tick.duration_ns)
            .collect();
        // Before the window has filled up, count only the time the server has been ticking.
        let elapsed = to_ns.saturating_sub(from_ns.max(self.started_ns));
        if durations.is_empty() || elapsed == 0 {
            return TickSummary::default();
        }
        durations.sort_unstable();
        let count = durations.len();
        let percentile = |percent: usize| {
            let rank = (count * percent).div_ceil(100).max(1);
            durations[rank - 1] as f64 / 1e6
        };
        TickSummary {
            ticks: count,
            tps: count as f64 / (elapsed as f64 / 1e9),
            mean_ms: durations.iter().sum::<u64>() as f64 / count as f64 / 1e6,
            median_ms: percentile(50),
            p95_ms: percentile(95),
            p99_ms: percentile(99),
            max_ms: percentile(100),
        }
    }

    /// Start and end times of the ticks after `from_ns` that took at least `min`.
    pub(crate) fn slow_spans(&self, from_ns: u64, min: Duration) -> Vec<(u64, u64)> {
        let min = min.as_nanos() as u64;
        self.ticks
            .iter()
            .filter(|tick| tick.ended_ns > from_ns && tick.duration_ns >= min)
            .map(|tick| (tick.ended_ns - tick.duration_ns, tick.ended_ns))
            .collect()
    }
}

/// CPU and memory use of the process.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct ProcessUsage {
    /// CPU seconds used per second, so 2.0 is two full cores.
    pub cpu_cores: f64,
    /// Share of the whole machine in use by all processes, from 0 to 1.
    pub system_cpu: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub peak_memory_bytes: Option<u64>,
}

/// CPU use of one thread.
#[derive(Clone, Debug)]
pub struct ThreadUsage {
    pub id: u64,
    pub name: String,
    pub cpu_cores: f64,
}

/// Turns the operating system's running totals into rates between two calls.
pub struct UsageMeter {
    at_ns: u64,
    process: Duration,
    system: Option<os::SystemTimes>,
    threads_at_ns: u64,
    threads: Vec<os::ThreadTimes>,
}

impl Default for UsageMeter {
    fn default() -> Self {
        Self {
            at_ns: now_ns(),
            process: os::process_cpu(),
            system: os::system_times(),
            threads_at_ns: now_ns(),
            threads: os::threads(),
        }
    }
}

impl UsageMeter {
    /// Usage since the previous call.
    pub fn process(&mut self) -> ProcessUsage {
        let now = now_ns();
        let process = os::process_cpu();
        let system = os::system_times();
        let elapsed = now.saturating_sub(self.at_ns).max(1) as f64;
        let system_cpu = self.system.zip(system).and_then(|(before, after)| {
            let total = after.total.saturating_sub(before.total);
            (total > 0).then(|| after.busy.saturating_sub(before.busy) as f64 / total as f64)
        });
        let usage = ProcessUsage {
            cpu_cores: process.saturating_sub(self.process).as_nanos() as f64 / elapsed,
            system_cpu,
            memory_bytes: os::memory(),
            peak_memory_bytes: os::peak_memory(),
        };
        self.at_ns = now;
        self.process = process;
        self.system = system;
        usage
    }

    /// Usage of each thread since the previous call, busiest first.
    pub fn threads(&mut self) -> Vec<ThreadUsage> {
        let now = now_ns();
        let threads = os::threads();
        let elapsed = now.saturating_sub(self.threads_at_ns).max(1) as f64;
        let mut usage: Vec<_> = threads
            .iter()
            .map(|thread| {
                let before = self
                    .threads
                    .iter()
                    .find(|before| before.id == thread.id)
                    .map_or(Duration::ZERO, |before| before.cpu);
                ThreadUsage {
                    id: thread.id,
                    name: thread.name.clone(),
                    cpu_cores: thread.cpu.saturating_sub(before).as_nanos() as f64 / elapsed,
                }
            })
            .collect();
        usage.sort_by(|a, b| b.cpu_cores.total_cmp(&a.cpu_cores));
        self.threads_at_ns = now;
        self.threads = threads;
        usage
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const SECOND: u64 = 1_000 * MS;

    #[test]
    fn tps_counts_finished_ticks_not_tick_time() {
        let mut history = TickHistory::default();
        // Ticks take 10 ms, but only ten of them finish each second.
        for tick in 1..=100 {
            history.record_at(tick, SECOND + tick as u64 * 100 * MS, 10 * MS);
        }
        let end = SECOND + 100 * 100 * MS;
        let summary = history.summary_between(end - 5 * SECOND, end);
        assert_eq!(summary.ticks, 50);
        assert!((summary.tps - 10.0).abs() < 0.01, "{summary:?}");
        assert!((summary.mean_ms - 10.0).abs() < 0.01);
    }

    #[test]
    fn a_young_server_is_not_reported_as_lagging() {
        let mut history = TickHistory::default();
        for tick in 1..=20 {
            history.record_at(tick, SECOND + tick as u64 * 50 * MS, MS);
        }
        let end = 2 * SECOND;
        let summary = history.summary_between(0, end);
        assert!((19.0..21.5).contains(&summary.tps), "{summary:?}");
    }

    #[test]
    fn a_sprint_that_replaced_the_history_does_not_lower_the_tps() {
        const TICKS: u64 = 2 * TICK_HISTORY as u64;
        let mut history = TickHistory::default();
        history.record_at(0, SECOND, MS);
        let start = 100 * SECOND;
        for tick in 1..=TICKS {
            history.record_at(tick as i64, start + tick * MS, MS);
        }
        let end = start + TICKS * MS;
        let summary = history.summary_between(0, end);
        assert!((999.0..1001.0).contains(&summary.tps), "{summary:?}");
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let mut history = TickHistory::default();
        for tick in 1..=100u64 {
            history.record_at(tick as i64, SECOND + tick * 50 * MS, tick * MS);
        }
        let summary = history.summary_between(0, 100 * SECOND);
        assert!((summary.median_ms - 50.0).abs() < 1e-9);
        assert!((summary.p95_ms - 95.0).abs() < 1e-9);
        assert!((summary.max_ms - 100.0).abs() < 1e-9);
    }

    #[test]
    fn slowest_ticks_are_kept_in_order() {
        let mut history = TickHistory::default();
        for tick in 0..50 {
            // 0, 7, 14, ... modulo 50 visits every duration once, out of order.
            let duration = (tick * 7 % 50) as u64;
            history.record_at(tick, SECOND * (tick as u64 + 2), duration * MS);
        }
        let slowest: Vec<_> = history.slowest().iter().map(|slow| slow.ms).collect();
        let expected: Vec<_> = (40..50).rev().map(f64::from).collect();
        assert_eq!(slowest, expected);
    }
}
