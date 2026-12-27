//! One measured run on a fresh world.

use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::time::Duration;

use puffkin_profiler::report::Report;
use serde::Serialize;
use tokio::time::{Instant, sleep};

use crate::bots::Bot;
use crate::server::Server;
use crate::workload::{RULES, Workload};

const VIEW_TIMEOUT: Duration = Duration::from_mins(1);
/// How long a moving client may take to receive the rest of its view after it stops.
const CATCH_UP_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(100);
const GAME_TICK: Duration = Duration::from_millis(50);
const LISTED_PROBLEMS: usize = 10;

pub struct RunOptions {
    pub workload: Workload,
    pub bots: usize,
    pub seconds: u32,
    pub warmup: u32,
    pub view_distance: NonZero<u8>,
    /// Added to the server's `puffkin.toml`.
    pub config: String,
    /// Console commands to run before the bots join.
    pub commands: Vec<String>,
    /// Extra word for `/profiler start <seconds>`.
    pub mode: &'static str,
}

/// Numbers that describe a run. Lower is better unless noted.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Metrics {
    pub mean_tick_ms: f64,
    pub median_tick_ms: f64,
    pub p95_tick_ms: f64,
    pub cpu_cores: f64,
    pub memory_mib: f64,
    /// Work done, not a cost.
    pub tps: f64,
    /// Work done, not a cost.
    pub chunks_per_second: f64,
}

#[derive(Debug, Serialize)]
pub struct RunResult {
    pub workload: Workload,
    pub bots: usize,
    /// A run with problems must not be used to judge a build.
    pub valid: bool,
    pub problems: Vec<String>,
    pub metrics: Metrics,
    /// Folder with the report as HTML, JSON and Markdown, and the server log.
    pub folder: PathBuf,
}

pub async fn run(binary: &Path, options: &RunOptions, output: &Path) -> Result<RunResult, String> {
    let scratch = tempfile::Builder::new()
        .prefix("puffkin-perf-")
        .tempdir()
        .map_err(|error| format!("Could not create a scratch folder: {error}"))?;
    let result = measure(binary, options, scratch.path(), output).await;
    // The log explains a failed run best, so it is kept in every case.
    let copied = copy_results(scratch.path(), output);
    let result = result?;
    copied.map_err(|error| format!("Could not save the results: {error}"))?;
    Ok(result)
}

async fn measure(
    binary: &Path,
    options: &RunOptions,
    folder: &Path,
    output: &Path,
) -> Result<RunResult, String> {
    let mut server =
        Server::start(binary, folder, options.view_distance.get(), &options.config).await?;
    for command in RULES
        .iter()
        .copied()
        .chain(options.commands.iter().map(String::as_str))
    {
        server.command(command).await?;
    }
    let mut bots = Vec::with_capacity(options.bots);
    for index in 0..options.bots {
        let name = format!("Perf{index}");
        let movement = options.workload.movement();
        let bot = Bot::join(server.address, name, options.view_distance, movement).await?;
        let (x, y, z) = options.workload.start_position(index);
        server
            .command(&format!("tp {} {x} {y} {z}", bot.name))
            .await?;
        bots.push(bot);
    }
    wait_for_start_positions(&bots, options.workload).await?;
    wait_for_views(&bots, VIEW_TIMEOUT).await?;
    for step in options.workload.setup() {
        for command in step {
            server.command(&command).await?;
        }
        sleep(GAME_TICK).await;
    }
    for bot in &bots {
        bot.start_moving();
    }
    sleep(Duration::from_secs(u64::from(options.warmup))).await;

    let before: Vec<_> = bots.iter().map(Bot::progress).collect();
    let started = Instant::now();
    let (report, _) = server.profile(options.seconds, options.mode).await?;
    let elapsed = started.elapsed().as_secs_f64();
    let after: Vec<_> = bots.iter().map(Bot::progress).collect();
    for bot in &bots {
        bot.stop_moving();
    }

    let mut problems = Vec::new();
    if let Err(problem) = wait_for_views(&bots, CATCH_UP_TIMEOUT).await {
        problems.push(problem);
    }
    let mut chunks = 0;
    for ((bot, before), after) in bots.iter().zip(&before).zip(&after) {
        chunks += after.chunks_since(before);
        if let Some(failure) = bot.failure() {
            problems.push(format!("{} {failure}", bot.name));
        } else if let Some(problem) = after.problem_since(before) {
            problems.push(format!("{} {problem}", bot.name));
        }
    }
    problems.extend(options.workload.problem(&report));
    problems.extend(server.errors());
    drop(bots);
    if let Err(problem) = server.stop().await {
        problems.push(problem);
    }
    problems.truncate(LISTED_PROBLEMS);

    Ok(RunResult {
        workload: options.workload,
        bots: options.bots,
        valid: problems.is_empty(),
        problems,
        metrics: metrics(&report, chunks as f64 / elapsed),
        folder: output.to_owned(),
    })
}

fn metrics(report: &Report, chunks_per_second: f64) -> Metrics {
    const MIB: f64 = 1024.0 * 1024.0;
    Metrics {
        mean_tick_ms: report.ticks.mean_ms,
        median_tick_ms: report.ticks.median_ms,
        p95_tick_ms: report.ticks.p95_ms,
        cpu_cores: report.process.cpu_cores,
        memory_mib: report.process.memory_bytes.unwrap_or_default() as f64 / MIB,
        tps: report.ticks.tps,
        chunks_per_second,
    }
}

async fn wait_for_start_positions(bots: &[Bot], workload: Workload) -> Result<(), String> {
    let deadline = Instant::now() + VIEW_TIMEOUT;
    for (index, bot) in bots.iter().enumerate() {
        let (x, _, z) = workload.start_position(index);
        loop {
            let position = bot.position();
            // `/tp` centers the player on the block.
            if (position.x - f64::from(x)).abs() <= 1.0 && (position.z - f64::from(z)).abs() <= 1.0
            {
                break;
            }
            if let Some(failure) = bot.failure() {
                return Err(format!("{} {failure}", bot.name));
            }
            if Instant::now() > deadline {
                return Err(format!("{} was not teleported to its start", bot.name));
            }
            sleep(POLL).await;
        }
    }
    Ok(())
}

async fn wait_for_views(bots: &[Bot], limit: Duration) -> Result<(), String> {
    let deadline = Instant::now() + limit;
    for bot in bots {
        loop {
            let missing = bot.missing_chunks();
            if missing == 0 {
                break;
            }
            if let Some(failure) = bot.failure() {
                return Err(format!("{} {failure}", bot.name));
            }
            if Instant::now() > deadline {
                return Err(format!("{} is missing {missing} chunks", bot.name));
            }
            sleep(POLL).await;
        }
    }
    Ok(())
}

fn copy_results(folder: &Path, output: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(output)?;
    std::fs::copy(folder.join("server.log"), output.join("server.log"))?;
    let Ok(reports) = std::fs::read_dir(folder.join("profiles")) else {
        return Ok(());
    };
    for report in reports {
        let path = report?.path();
        if let Some(extension) = path.extension() {
            std::fs::copy(&path, output.join("report").with_extension(extension))?;
        }
    }
    Ok(())
}
