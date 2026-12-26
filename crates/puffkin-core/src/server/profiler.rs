//! Tick statistics, captures, the lag watcher and live monitors.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use puffkin_config::ProfilerConfig;
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_profiler::capture::{self, Options, Permit, StartError};
use puffkin_profiler::report::{Context, Report, ServerInfo, WorldInfo};
use puffkin_profiler::scope::{Phase, PhaseTotals, WorldId};
use puffkin_profiler::stats::{ProcessUsage, SlowTick, TickHistory, TickSummary, UsageMeter};
use puffkin_util::text::TextComponent;
use rustc_hash::FxHashMap;
use time::OffsetDateTime;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::build_info::commit;
use crate::entity::player::Player;
use crate::server::Server;
use crate::server::tick_rate_manager::ServerTickRateManager;
use crate::world::bossbar::{Bossbar, BossbarColor, BossbarDivisions};

pub const PERMISSION: &str = "puffkin:command.profiler";

/// Vanilla's tick time average spans 100 ticks, which is this long at 20 TPS.
pub const RECENT: Duration = Duration::from_secs(5);
/// Loading spawn chunks makes the first ticks slow on every start.
const STARTUP_GRACE: Duration = Duration::from_mins(1);
const WATCH_INTERVAL: Duration = Duration::from_secs(1);
/// `/profiler worlds` averages phase times over this many watcher rounds.
const PHASE_WINDOW: usize = 10;
const AUTO_REPORT_SUFFIX: &str = "-lag";
const REPORT_EXTENSIONS: [&str; 3] = ["html", "json", "md"];

/// Why and how a capture runs.
pub struct CaptureRequest {
    pub options: Options,
    /// Keep only samples from ticks at least this long.
    pub slow_only: Option<Duration>,
    pub reason: String,
    automatic: bool,
}

impl CaptureRequest {
    #[must_use]
    pub const fn manual(options: Options, slow_only: Option<Duration>, reason: String) -> Self {
        Self {
            options,
            slow_only,
            reason,
            automatic: false,
        }
    }
}

pub struct FinishedCapture {
    /// Path of the HTML page. The JSON and Markdown files sit next to it.
    pub page: PathBuf,
    pub report: Report,
}

#[derive(Debug)]
pub enum CaptureError {
    Start(StartError),
    Cancelled,
    Write(io::Error),
}

struct ActiveCapture {
    started: Instant,
    duration: Duration,
    stop: Arc<AtomicBool>,
    discard: Arc<AtomicBool>,
}

struct Monitor {
    player: Weak<Player>,
    bossbar: Bossbar,
}

struct Watched {
    usage: ProcessUsage,
    phases: VecDeque<(Instant, PhaseTotals)>,
}

pub struct Profiler {
    history: Mutex<TickHistory>,
    active: Mutex<Option<ActiveCapture>>,
    monitors: Mutex<FxHashMap<Uuid, Monitor>>,
    watched: Mutex<Watched>,
    lag_listener: OnceLock<fn(&Report)>,
}

impl Default for Profiler {
    fn default() -> Self {
        Self {
            history: Mutex::default(),
            active: Mutex::default(),
            monitors: Mutex::default(),
            watched: Mutex::new(Watched {
                usage: ProcessUsage::default(),
                phases: VecDeque::new(),
            }),
            lag_listener: OnceLock::new(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Profiler {
    pub(crate) fn record_tick(&self, tick: i32, duration: Duration) {
        lock(&self.history).record(i64::from(tick), duration);
    }

    #[must_use]
    pub fn ticks(&self, window: Duration) -> TickSummary {
        lock(&self.history).summary(window)
    }

    #[must_use]
    pub fn slowest_ticks(&self) -> Vec<SlowTick> {
        lock(&self.history).slowest()
    }

    /// Ticks finished per second. A catch-up tick may land in the window, so it is
    /// capped at the tick rate unless the server is sprinting.
    #[must_use]
    pub fn tps(&self, manager: &ServerTickRateManager) -> f64 {
        let tps = self.ticks(RECENT).tps;
        if manager.is_sprinting() {
            tps
        } else {
            tps.min(f64::from(manager.tickrate()))
        }
    }

    fn record_usage(&self, usage: ProcessUsage) {
        let mut watched = lock(&self.watched);
        watched.usage = usage;
        if watched.phases.len() == PHASE_WINDOW {
            watched.phases.pop_front();
        }
        watched
            .phases
            .push_back((Instant::now(), PhaseTotals::now()));
    }

    /// CPU and memory use over the last second.
    #[must_use]
    pub fn usage(&self) -> ProcessUsage {
        lock(&self.watched).usage
    }

    /// Mean milliseconds per second of wall time that each world spent in each phase.
    #[must_use]
    pub fn phase_times(&self) -> Vec<(WorldId, Phase, f64)> {
        let watched = lock(&self.watched);
        let Some((since, earlier)) = watched.phases.front() else {
            return Vec::new();
        };
        let seconds = since.elapsed().as_secs_f64();
        PhaseTotals::now()
            .since(earlier)
            .map(|(world, phase, nanos)| (world, phase, nanos as f64 / 1e6 / seconds))
            .collect()
    }

    /// Calls `listener` with every automatic lag profile. Only the first listener counts.
    pub fn on_lag(&self, listener: fn(&Report)) {
        let _ = self.lag_listener.set(listener);
    }

    /// Time the running capture has been going, and its full length.
    #[must_use]
    pub fn running_capture(&self) -> Option<(Duration, Duration)> {
        lock(&self.active)
            .as_ref()
            .map(|active| (active.started.elapsed(), active.duration))
    }

    /// Ends the running capture early. `false` when there is none.
    pub fn stop_capture(&self, discard: bool) -> bool {
        lock(&self.active).as_ref().is_some_and(|active| {
            active.discard.fetch_or(discard, Ordering::Relaxed);
            active.stop.store(true, Ordering::Relaxed);
            true
        })
    }

    /// Records on a new thread and calls `finished` there once the report is written.
    pub fn start_capture(
        &self,
        server: &Arc<Server>,
        request: CaptureRequest,
        finished: impl FnOnce(Result<FinishedCapture, CaptureError>) + Send + 'static,
    ) -> Result<(), StartError> {
        let permit = Permit::acquire(&request.options)?;
        let stop = Arc::new(AtomicBool::new(false));
        let discard = Arc::new(AtomicBool::new(false));
        *lock(&self.active) = Some(ActiveCapture {
            started: Instant::now(),
            duration: request.options.duration,
            stop: stop.clone(),
            discard: discard.clone(),
        });
        if !request.automatic {
            lock(&self.history).reset_slowest();
        }

        let server = server.clone();
        // Shutdown waits for the token, so a stopped capture still writes its report.
        let token = server.tasks.token();
        let spawned = std::thread::Builder::new()
            .name("Profiler".to_owned())
            .spawn(move || {
                let _token = token;
                let recording = capture::run(&permit, &request.options, &stop);
                *lock(&server.profiler.active) = None;
                let result = match recording {
                    Err(error) => Err(CaptureError::Start(error)),
                    Ok(_) if discard.load(Ordering::Relaxed) => Err(CaptureError::Cancelled),
                    Ok(recording) => {
                        // Naming functions takes a while and must not hold up the tick.
                        let history = lock(&server.profiler.history).clone();
                        if request.automatic {
                            lock(&server.profiler.history).reset_slowest();
                        }
                        let context = report_context(&server, &request);
                        let report = Report::build(&recording, &history, &context);
                        write_report(&server.advanced_config.profiler, &report, request.automatic)
                            .map(|page| FinishedCapture { page, report })
                            .map_err(CaptureError::Write)
                    }
                };
                drop(permit);
                finished(result);
            });
        if let Err(error) = spawned {
            *lock(&self.active) = None;
            error!("Failed to start the profiler thread: {error}");
        }
        Ok(())
    }

    /// Shows or hides the live boss bar. Returns whether it is shown now.
    pub fn toggle_monitor(&self, server: &Server, player: &Arc<Player>) -> bool {
        let removed = lock(&self.monitors).remove(&player.gameprofile.id);
        if let Some(monitor) = removed {
            player.remove_bossbar(monitor.bossbar.uuid);
            return false;
        }
        let bossbar = self.monitor_bossbar(server, Uuid::new_v4());
        player.send_bossbar(&bossbar);
        lock(&self.monitors).insert(
            player.gameprofile.id,
            Monitor {
                player: Arc::downgrade(player),
                bossbar,
            },
        );
        true
    }

    fn monitor_bossbar(&self, server: &Server, uuid: Uuid) -> Bossbar {
        let ticks = self.ticks(RECENT);
        let usage = self.usage();
        let budget = tick_budget_ms(server);
        let mut bossbar = Bossbar::new(TextComponent::text(format!(
            "TPS {:.1}  |  {:.1} ms (max {:.0})  |  CPU {:.1} cores  |  RAM {}",
            self.tps(&server.tick_rate_manager),
            ticks.mean_ms,
            ticks.max_ms,
            usage.cpu_cores,
            usage
                .memory_bytes
                .map_or_else(|| "?".to_owned(), format_bytes),
        )));
        bossbar.uuid = uuid;
        bossbar.health = (ticks.mean_ms / budget).clamp(0.0, 1.0) as f32;
        bossbar.color = match TickLoad::new(ticks.mean_ms, budget) {
            TickLoad::Fine => BossbarColor::Green,
            TickLoad::Busy => BossbarColor::Yellow,
            TickLoad::Overloaded => BossbarColor::Red,
        };
        bossbar.division = BossbarDivisions::Notches10;
        bossbar
    }

    fn update_monitors(&self, server: &Server) {
        lock(&self.monitors).retain(|_, monitor| {
            let Some(player) = monitor.player.upgrade() else {
                return false;
            };
            // A client that rejoined has a new player and no bar to update.
            let is_online = server
                .get_player_by_uuid(player.gameprofile.id)
                .is_some_and(|online| Arc::ptr_eq(&online, &player));
            if !is_online {
                return false;
            }
            if !player.has_permission(server, PERMISSION) {
                player.remove_bossbar(monitor.bossbar.uuid);
                return false;
            }
            let bossbar = self.monitor_bossbar(server, monitor.bossbar.uuid);
            player.update_bossbar_title(&bossbar.uuid, bossbar.title.clone());
            player.update_bossbar_health(&bossbar.uuid, bossbar.health);
            if bossbar.color != monitor.bossbar.color {
                player.update_bossbar_style(&bossbar.uuid, bossbar.color, bossbar.division);
            }
            monitor.bossbar = bossbar;
            true
        });
    }
}

/// How much of the time limit a tick takes.
#[derive(Clone, Copy)]
pub enum TickLoad {
    Fine,
    Busy,
    Overloaded,
}

impl TickLoad {
    #[must_use]
    pub fn new(ms: f64, budget_ms: f64) -> Self {
        let load = ms / budget_ms;
        if load >= 1.0 {
            Self::Overloaded
        } else if load >= 0.75 {
            Self::Busy
        } else {
            Self::Fine
        }
    }
}

#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    let mib = bytes as f64 / MIB;
    if mib >= 1024.0 {
        format!("{:.2} GiB", mib / 1024.0)
    } else {
        format!("{mib:.0} MiB")
    }
}

#[must_use]
pub fn tick_budget_ms(server: &Server) -> f64 {
    server.tick_rate_manager.nanoseconds_per_tick() as f64 / 1e6
}

/// Refreshes usage and monitors once a second and records a profile when the server lags.
pub(super) async fn watch(server: Arc<Server>) {
    let started = Instant::now();
    let mut meter = UsageMeter::default();
    let mut last_capture: Option<Instant> = None;
    let mut interval = tokio::time::interval(WATCH_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            () = server.stop_token.cancelled() => break,
            _ = interval.tick() => {}
        }
        let profiler = &server.profiler;
        let usage = meter.process();
        profiler.record_usage(usage);
        profiler.update_monitors(&server);

        let config = &server.advanced_config.profiler;
        let cooldown = Duration::from_secs(u64::from(config.auto_capture_cooldown));
        if config.auto_capture
            && started.elapsed() >= STARTUP_GRACE
            && last_capture.is_none_or(|last| last.elapsed() >= cooldown)
            && !server.tick_rate_manager.is_sprinting()
            && start_lag_capture(&server)
        {
            last_capture = Some(Instant::now());
        }
    }
    server.profiler.stop_capture(false);
}

fn start_lag_capture(server: &Arc<Server>) -> bool {
    let ticks = server.profiler.ticks(RECENT);
    let budget = tick_budget_ms(server);
    if ticks.mean_ms <= budget {
        return false;
    }
    let seconds = u64::from(server.advanced_config.profiler.auto_capture_seconds.max(1));
    let request = CaptureRequest {
        options: Options {
            interval: Some(capture::DEFAULT_INTERVAL),
            duration: Duration::from_secs(seconds).min(capture::MAX_DURATION),
            allocations: false,
        },
        slow_only: None,
        reason: format!(
            "ticks took {:.1} ms on average, the limit is {budget:.1} ms",
            ticks.mean_ms
        ),
        automatic: true,
    };
    let listener = server.profiler.lag_listener.get().copied();
    let started = server
        .profiler
        .start_capture(server, request, move |result| match result {
            Ok(capture) => {
                info!("Lag profile saved to {}", capture.page.display());
                if let Some(listener) = listener {
                    listener(&capture.report);
                }
            }
            Err(CaptureError::Cancelled) => {}
            Err(CaptureError::Start(error)) => warn!("Could not profile the lag: {error}"),
            Err(CaptureError::Write(error)) => error!("Failed to save the lag profile: {error}"),
        });
    if started.is_ok() {
        warn!(
            "Ticks take {:.1} ms on average (limit {budget:.1} ms). Recording a {seconds} s profile",
            ticks.mean_ms
        );
    }
    started.is_ok()
}

#[must_use]
pub fn world_infos(server: &Server) -> Vec<WorldInfo> {
    server
        .worlds
        .load()
        .iter()
        .map(|world| {
            let entities = world.entities.load();
            let mut entity_types = BTreeMap::new();
            for entity in entities.iter() {
                let name = entity.get_entity().entity_type.resource_name;
                *entity_types.entry(name.to_owned()).or_default() += 1;
            }
            WorldInfo {
                name: world.profiler_id.name(),
                players: world.players.load().len(),
                entities: entities.len(),
                entity_types,
                block_entities: world.block_entities.iter().map(|chunk| chunk.len()).sum(),
                scheduled_blocks: world.level.scheduled_block_count(),
                loaded_chunks: world.level.loaded_chunk_count(),
            }
        })
        .collect()
}

fn report_context(server: &Server, request: &CaptureRequest) -> Context {
    Context {
        server: ServerInfo {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit: commit().hash.to_owned(),
            build: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .to_owned(),
            minecraft: CURRENT_MC_VERSION.to_string(),
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            cpus: std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs()),
        },
        reason: request.reason.clone(),
        tick_budget_ms: tick_budget_ms(server),
        slow_only: request.slow_only,
        worlds: world_infos(server),
    }
}

fn write_report(config: &ProfilerConfig, report: &Report, automatic: bool) -> io::Result<PathBuf> {
    let directory = Path::new(&config.directory);
    std::fs::create_dir_all(directory)?;
    // Like the log, which falls back to UTC as well.
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    let name = format!(
        "{}-{:02}-{:02}_{:02}.{:02}.{:02}{}",
        now.year(),
        now.month() as u8,
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        if automatic { AUTO_REPORT_SUFFIX } else { "" },
    );
    let page = directory.join(format!("{name}.html"));
    std::fs::write(&page, report.to_html()?)?;
    std::fs::write(directory.join(format!("{name}.md")), report.to_markdown())?;
    // Tools wait for the JSON file, so it appears last and complete.
    let partial = directory.join(format!("{name}.json.tmp"));
    std::fs::write(&partial, report.to_json()?)?;
    std::fs::rename(&partial, directory.join(format!("{name}.json")))?;
    if automatic {
        remove_old_reports(directory, config.max_auto_reports.max(1))?;
    }
    Ok(page)
}

/// The folder is configurable and may hold other files, so only exact names count.
fn is_auto_report(name: &str) -> bool {
    const PATTERN: &[u8] = b"0000-00-00_00.00.00";
    name.strip_suffix(AUTO_REPORT_SUFFIX).is_some_and(|time| {
        time.len() == PATTERN.len()
            && time.bytes().zip(PATTERN).all(|(byte, &expected)| {
                if expected == b'0' {
                    byte.is_ascii_digit()
                } else {
                    byte == expected
                }
            })
    })
}

/// Deletes the oldest automatic reports. Names start with the date, so they sort by age.
fn remove_old_reports(directory: &Path, keep: usize) -> io::Result<()> {
    let mut names: Vec<String> = std::fs::read_dir(directory)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter_map(|file| Some(file.strip_suffix(".html")?.to_owned()))
        .filter(|name| is_auto_report(name))
        .collect();
    names.sort_unstable();
    let excess = names.len().saturating_sub(keep);
    for name in &names[..excess] {
        for extension in REPORT_EXTENSIONS {
            match std::fs::remove_file(directory.join(format!("{name}.{extension}"))) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_oldest_automatic_reports_are_removed() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let files = [
            "2026-01-01_10.00.00-lag.html",
            "2026-01-01_10.00.00-lag.json",
            "2026-01-02_10.00.00-lag.html",
            "2026-01-03_10.00.00-lag.html",
            "2025-01-01_10.00.00.html",
            "chunk-lag.html",
            "notes.txt",
        ];
        for file in files {
            std::fs::write(directory.path().join(file), "")?;
        }
        remove_old_reports(directory.path(), 2)?;
        for (index, file) in files.iter().enumerate() {
            assert_eq!(directory.path().join(file).exists(), index >= 2, "{file}");
        }
        Ok(())
    }
}
