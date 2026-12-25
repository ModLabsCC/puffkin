use std::fmt::Write as _;
use std::time::Duration;

use puffkin_profiler::capture::{self, Options, StartError};
use puffkin_profiler::stats::{TickSummary, UsageMeter};
use puffkin_util::PermissionLvl;
use puffkin_util::permission::{Permission, PermissionDefault, PermissionRegistry};
use puffkin_util::text::{TextComponent, click::ClickEvent, color::NamedColor};

use puffkin_core::command::argument_builder::{ArgumentBuilder, argument, command, literal};
use puffkin_core::command::argument_types::core::integer::IntegerArgumentType;
use puffkin_core::command::context::command_context::CommandContext;
use puffkin_core::command::context::command_source::CommandSource;
use puffkin_core::command::errors::error_types::LiteralCommandErrorType;
use puffkin_core::command::node::dispatcher::CommandDispatcher;
use puffkin_core::command::node::{CommandExecutor, CommandExecutorResult};
use puffkin_core::server::Server;
use puffkin_core::server::profiler::{
    CaptureError, CaptureRequest, FinishedCapture, PERMISSION, format_bytes, tick_budget_ms,
    world_infos,
};

mod menu;

const DESCRIPTION: &str = "Measures and profiles the server.";
const DEFAULT_SECONDS: i32 = 30;
const ARG_SECONDS: &str = "seconds";
const ARG_MILLISECONDS: &str = "milliseconds";
const LISTED_THREADS: usize = 10;
const LISTED_FUNCTIONS: usize = 3;
const LISTED_PHASES: usize = 4;
const HEALTH_WINDOWS: [(&str, Duration); 3] = [
    ("10 s", Duration::from_secs(10)),
    ("1 min", Duration::from_mins(1)),
    ("15 min", Duration::from_mins(15)),
];

const ALREADY_RUNNING_ERROR: LiteralCommandErrorType =
    LiteralCommandErrorType::new("A profile is already being recorded");
const NOT_RUNNING_ERROR: LiteralCommandErrorType =
    LiteralCommandErrorType::new("No profile is being recorded");
const UNSUPPORTED_ERROR: LiteralCommandErrorType =
    LiteralCommandErrorType::new("Thread sampling is not supported on this platform");
const NO_ALLOCATOR_ERROR: LiteralCommandErrorType =
    LiteralCommandErrorType::new("This build cannot record allocations");

#[derive(Clone, Copy)]
enum Mode {
    Cpu,
    /// Only ticks at or above the given length.
    Slow,
    Allocations,
    /// Tick, phase and thread times without samples.
    Ticks,
}

struct StartExecutor {
    mode: Mode,
    has_seconds: bool,
}

impl CommandExecutor for StartExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        menu::close(&context.source);
        let seconds = if self.has_seconds {
            IntegerArgumentType::get(context, ARG_SECONDS)?
        } else {
            DEFAULT_SECONDS
        };
        let slow_only = if matches!(self.mode, Mode::Slow) {
            let millis = IntegerArgumentType::get(context, ARG_MILLISECONDS)?;
            Some(Duration::from_millis(u64::from(millis.unsigned_abs())))
        } else {
            None
        };
        let options = Options {
            interval: (!matches!(self.mode, Mode::Ticks)).then_some(capture::DEFAULT_INTERVAL),
            duration: Duration::from_secs(u64::from(seconds.unsigned_abs())),
            allocations: matches!(self.mode, Mode::Allocations),
        };
        let request = CaptureRequest::manual(options, slow_only, "started by command".to_owned());
        let source = context.source.clone();
        let server = context.server();
        server
            .profiler
            .start_capture(server, request, move |result| match result {
                Ok(capture) => send_result(&source, &capture),
                Err(CaptureError::Cancelled) => {
                    send_line(&source, "Profile discarded".to_owned());
                }
                Err(CaptureError::Start(error)) => {
                    source.send_error(TextComponent::text(format!("Profiling failed: {error}")));
                }
                Err(CaptureError::Write(error)) => {
                    source.send_error(TextComponent::text(format!(
                        "Could not save the profile: {error}"
                    )));
                }
            })
            .map_err(|error| {
                match error {
                    StartError::AlreadyRunning => &ALREADY_RUNNING_ERROR,
                    StartError::UnsupportedPlatform => &UNSUPPORTED_ERROR,
                    StartError::NoAllocator => &NO_ALLOCATOR_ERROR,
                }
                .create_without_context()
            })?;
        context.source.send_feedback(
            TextComponent::text(format!(
                "Recording for {seconds} seconds. /profiler stop ends it early"
            )),
            true,
        );
        Ok(seconds)
    }
}

fn send_line(source: &CommandSource, line: String) {
    source.send_message(TextComponent::text(line));
}

fn tick_line(ticks: &TickSummary) -> String {
    format!(
        "{:.1} TPS, tick times: mean {:.2} ms, median {:.2}, 95% {:.2}, max {:.2}",
        ticks.tps, ticks.mean_ms, ticks.median_ms, ticks.p95_ms, ticks.max_ms
    )
}

fn send_result(source: &CommandSource, capture: &FinishedCapture) {
    let report = &capture.report;
    send_line(source, tick_line(&report.ticks));
    let busy_ms: f64 = report.threads.iter().map(|thread| thread.cpu_ms).sum();
    let mut functions: Vec<_> = report
        .functions
        .iter()
        .filter(|function| function.self_cpu_ms >= 1.0)
        .collect();
    functions.sort_by(|a, b| b.self_cpu_ms.total_cmp(&a.self_cpu_ms));
    for function in functions.into_iter().take(LISTED_FUNCTIONS) {
        send_line(
            source,
            format!(
                "{:.1}% {} (mostly {})",
                100.0 * function.self_cpu_ms / busy_ms.max(f64::EPSILON),
                function.name,
                function.hottest_in
            ),
        );
    }
    let page = capture.page.display().to_string();
    source.send_message(
        TextComponent::text("Profile saved to ").add_child(
            TextComponent::text(page.clone())
                .color_named(NamedColor::Green)
                .click_event(ClickEvent::CopyToClipboard { value: page.into() }),
        ),
    );
}

struct StopExecutor {
    discard: bool,
}

impl CommandExecutor for StopExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        menu::close(&context.source);
        if !context.server().profiler.stop_capture(self.discard) {
            return Err(NOT_RUNNING_ERROR.create_without_context());
        }
        if !self.discard {
            send_line(&context.source, "Writing the report...".to_owned());
        }
        Ok(1)
    }
}

struct StatusExecutor;

impl CommandExecutor for StatusExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let running = context.server().profiler.running_capture();
        send_line(
            &context.source,
            running.map_or_else(
                || "No profile is being recorded".to_owned(),
                |(elapsed, duration)| {
                    format!(
                        "Recording: {} of {} s",
                        elapsed.as_secs(),
                        duration.as_secs()
                    )
                },
            ),
        );
        Ok(i32::from(running.is_some()))
    }
}

struct HealthExecutor;

impl CommandExecutor for HealthExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        let server = context.server();
        let profiler = &server.profiler;
        let tps = profiler.tps(&server.tick_rate_manager) as i32;
        if let Some(player) = context.source.as_player()
            && player.as_java().is_some()
        {
            menu::show(server, &player);
            return Ok(tps);
        }
        for (name, window) in HEALTH_WINDOWS {
            let ticks = profiler.ticks(window);
            send_line(
                &context.source,
                format!("Last {name}: {}", tick_line(&ticks)),
            );
        }
        let usage = profiler.usage();
        let mut line = format!("CPU: {:.2} cores", usage.cpu_cores);
        if let Some(system) = usage.system_cpu {
            let _ = write!(line, ", whole machine {:.0}%", system * 100.0);
        }
        if let Some(memory) = usage.memory_bytes {
            let _ = write!(line, ". RAM: {}", format_bytes(memory));
        }
        if let Some(peak) = usage.peak_memory_bytes {
            let _ = write!(line, " (peak {})", format_bytes(peak));
        }
        send_line(&context.source, line);
        if let Some(slowest) = profiler.slowest_ticks().first() {
            let causes: Vec<_> = slowest
                .phases
                .iter()
                .take(LISTED_PHASES)
                .map(|phase| format!("{} {} {:.1} ms", phase.world, phase.phase, phase.ms))
                .collect();
            send_line(
                &context.source,
                format!(
                    "Slowest tick: {:.1} ms, {:.0} s ago ({})",
                    slowest.ms,
                    slowest.seconds_ago,
                    causes.join(", ")
                ),
            );
        }
        Ok(tps)
    }
}

struct ThreadsExecutor;

impl CommandExecutor for ThreadsExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        menu::close(&context.source);
        let source = context.source.clone();
        context.server().runtime.spawn(async move {
            let mut meter = UsageMeter::default();
            tokio::time::sleep(Duration::from_secs(1)).await;
            let threads = meter.threads();
            let total: f64 = threads.iter().map(|thread| thread.cpu_cores).sum();
            send_line(
                &source,
                format!(
                    "{} threads used {total:.2} cores over the last second",
                    threads.len()
                ),
            );
            let active = threads.iter().filter(|thread| thread.cpu_cores >= 0.001);
            for thread in active.take(LISTED_THREADS) {
                send_line(
                    &source,
                    format!("{:.1}% {}", thread.cpu_cores * 100.0, thread.name),
                );
            }
        });
        Ok(1)
    }
}

struct WorldsExecutor;

impl WorldsExecutor {
    fn phase_line(server: &Server, world: &str) -> String {
        let tps = server.profiler.ticks(Duration::from_secs(10)).tps;
        let mut phases: Vec<_> = server
            .profiler
            .phase_times()
            .into_iter()
            .filter(|(id, ..)| id.name() == world)
            .map(|(_, phase, ms)| (phase.name(), ms / tps.max(1.0)))
            .collect();
        phases.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f64 = phases.iter().map(|(_, ms)| ms).sum();
        let listed: Vec<_> = phases
            .iter()
            .take(LISTED_PHASES)
            .map(|(name, ms)| format!("{name} {ms:.2}"))
            .collect();
        format!("  {total:.2} ms per tick: {}", listed.join(", "))
    }
}

impl CommandExecutor for WorldsExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        menu::close(&context.source);
        let server = context.server();
        let worlds = world_infos(server);
        for world in &worlds {
            send_line(
                &context.source,
                format!(
                    "{}: {} players, {} entities, {} block entities, {} chunks",
                    world.name,
                    world.players,
                    world.entities,
                    world.block_entities,
                    world.loaded_chunks
                ),
            );
            send_line(&context.source, Self::phase_line(server, &world.name));
        }
        send_line(
            &context.source,
            format!("The limit is {:.1} ms per tick", tick_budget_ms(server)),
        );
        Ok(worlds.len() as i32)
    }
}

struct MonitorExecutor;

impl CommandExecutor for MonitorExecutor {
    fn execute(&self, context: &CommandContext) -> CommandExecutorResult {
        menu::close(&context.source);
        context.source.player_or_err()?;
        let server = context.server();
        let shown = context
            .source
            .as_player()
            .is_some_and(|player| server.profiler.toggle_monitor(server, &player));
        send_line(
            &context.source,
            if shown {
                "Live monitor on. Run the command again to hide it"
            } else {
                "Live monitor off"
            }
            .to_owned(),
        );
        Ok(i32::from(shown))
    }
}

pub fn register(dispatcher: &mut CommandDispatcher, registry: &PermissionRegistry) {
    registry.register_permission_or_panic(Permission::new(
        PERMISSION,
        DESCRIPTION,
        PermissionDefault::Op(PermissionLvl::Four),
    ));

    let start = |mode| StartExecutor {
        mode,
        has_seconds: true,
    };
    let max_seconds = capture::MAX_DURATION.as_secs() as i32;
    dispatcher.register(
        command("profiler", DESCRIPTION)
            .requires(PERMISSION)
            .then(
                literal("start")
                    .executes(StartExecutor {
                        mode: Mode::Cpu,
                        has_seconds: false,
                    })
                    .then(
                        argument(ARG_SECONDS, IntegerArgumentType::new(1, max_seconds))
                            .executes(start(Mode::Cpu))
                            .then(
                                literal("slow").then(
                                    argument(ARG_MILLISECONDS, IntegerArgumentType::with_min(1))
                                        .executes(start(Mode::Slow)),
                                ),
                            )
                            .then(literal("alloc").executes(start(Mode::Allocations)))
                            .then(literal("ticks").executes(start(Mode::Ticks))),
                    ),
            )
            .then(literal("stop").executes(StopExecutor { discard: false }))
            .then(literal("cancel").executes(StopExecutor { discard: true }))
            .then(literal("status").executes(StatusExecutor))
            .then(literal("health").executes(HealthExecutor))
            .then(literal("threads").executes(ThreadsExecutor))
            .then(literal("worlds").executes(WorldsExecutor))
            .then(literal("monitor").executes(MonitorExecutor)),
    );
}
