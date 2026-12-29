//! Looks after ticks that do not end, like vanilla's `ServerWatchdog`. It first reports what the
//! server does, because the tick can still end. Then it restarts the server, or stops it.

use std::{
    sync::{Arc, atomic::Ordering},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
use puffkin_core::hot_restart;
use puffkin_core::{SERVER_EXIT_CODE, crash::CrashReport, server::Server, stop_server};
use puffkin_profiler::dump;
use tracing::{error, info, warn};

const CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// A tick is reported after this part of the time that it can take.
const REPORT_PART: u32 = 4;
/// Limits the reports of a server that is slow again and again, for example because of its disk.
const REPORT_INTERVAL: Duration = Duration::from_hours(1);
const MAX_REPORT_TIME: Duration = Duration::from_secs(10);
/// How long the server can take to stop. It can need a lock that the hanging thread holds.
const MAX_STOP_TIME: Duration = Duration::from_mins(1);
/// Restarting does not help a server that hangs again so soon.
#[cfg(target_os = "linux")]
const MIN_TIME_BETWEEN_RESTARTS: Duration = Duration::from_mins(10);

/// The tick that the server is in.
#[derive(Default)]
struct CurrentTick {
    number: i32,
    /// This counts checks, because a clock goes on while the machine sleeps or the process is
    /// paused.
    lasts: Duration,
    is_reported: bool,
}

impl CurrentTick {
    fn check(&mut self, number: i32) {
        if number == self.number {
            self.lasts += CHECK_INTERVAL;
            return;
        }
        if self.is_reported {
            info!(
                "The slow server tick ended after about {} seconds, the server goes on",
                self.lasts.as_secs()
            );
        }
        *self = Self {
            number,
            ..Self::default()
        };
    }
}

pub fn start(server: &Arc<Server>) {
    let limit = match u64::try_from(server.basic_config.max_tick_time) {
        Ok(limit @ 1..) => Duration::from_millis(limit),
        _ => return,
    };
    let server = server.clone();
    if let Err(err) = thread::Builder::new()
        .name("Watchdog".into())
        .spawn(move || watch(&server, limit))
    {
        warn!("Failed to start the watchdog: {err}");
    }
}

fn watch(server: &Arc<Server>, limit: Duration) {
    let started = Instant::now();
    let mut tick = CurrentTick::default();
    let mut last_report: Option<(Instant, JoinHandle<()>)> = None;
    while !server.ticker_stopped.is_cancelled() {
        thread::sleep(CHECK_INTERVAL);
        tick.check(server.tick_count.load(Ordering::Relaxed));
        let tick_time = server.tick_rate_manager.nanoseconds_per_tick();
        let tick_time = Duration::from_nanos(tick_time.unsigned_abs());
        // Vanilla counts from when the next tick is due.
        let late = tick.lasts.saturating_sub(tick_time);
        let hangs = late > limit;
        let can_report = last_report
            .as_ref()
            .is_none_or(|(time, _)| time.elapsed() > REPORT_INTERVAL);
        if !tick.is_reported && (hangs || late > limit / REPORT_PART && can_report) {
            tick.is_reported = true;
            let lasts = tick.lasts;
            // Reading the threads can wait for the hanging one as well.
            last_report = thread::Builder::new()
                .name("Watchdog-Report".into())
                .spawn(move || report(lasts, tick_time))
                .ok()
                .map(|report| (Instant::now(), report));
        }
        if hangs {
            if let Some((time, report)) = &last_report {
                while !report.is_finished() && time.elapsed() < MAX_REPORT_TIME {
                    thread::sleep(CHECK_INTERVAL);
                }
            }
            recover(server, started);
        }
    }
}

/// Saves what all threads do to `crash-reports/` and sends it.
pub fn report(lasts: Duration, tick_time: Duration) {
    let message = format!(
        "A single server tick takes {:.2} seconds so far (should be max {:.2})",
        lasts.as_secs_f64(),
        tick_time.as_secs_f64()
    );
    error!("{message}");
    let threads = dump::threads();
    let description = dump::describe(&threads);
    match CrashReport::save_threads(&message, &description) {
        Ok(path) => error!(
            "What every thread was doing has been saved to: {}",
            path.display()
        ),
        Err(err) => error!("Failed to save what every thread was doing: {err}"),
    }
    crate::error_reporting::report_hanging_tick(&threads, description);
}

#[cfg(target_os = "linux")]
fn can_restart(started: Instant) -> bool {
    !hot_restart::follows_hang() || started.elapsed() > MIN_TIME_BETWEEN_RESTARTS
}

#[cfg(not(target_os = "linux"))]
const fn can_restart(_started: Instant) -> bool {
    false
}

/// Stops the server without the tick that hangs. On Linux it starts again.
fn recover(server: &Arc<Server>, started: Instant) -> ! {
    let restarts = !server.stop_token.is_cancelled() && can_restart(started);
    error!(
        "Considering the server to be crashed, it {}",
        if restarts { "restarts" } else { "stops" }
    );
    let stopping_server = server.clone();
    server.runtime.spawn(async move {
        #[cfg(target_os = "linux")]
        let restarts = restarts
            && hot_restart::accept_despite_hang()
                .await
                .inspect_err(|err| error!("Cannot take the players along: {err}"))
                .is_ok();
        if !restarts {
            SERVER_EXIT_CODE.store(1, Ordering::Release);
        }
        stopping_server.abandon_tick();
        stop_server();
    });
    thread::sleep(MAX_STOP_TIME);
    error!("The hanging tick also blocks the save, the server continues from the last autosave");
    #[cfg(target_os = "linux")]
    if restarts {
        let err = hot_restart::start_over();
        error!("Failed to restart: {err}");
    }
    exit_now();
}

/// Ends the process without its exit handlers, which could wait for the hanging thread as well.
fn exit_now() -> ! {
    // SAFETY: Has no requirements.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    unsafe {
        libc::_exit(1)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    std::process::exit(1)
}
