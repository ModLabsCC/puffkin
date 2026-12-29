//! Runs a server build under a workload and reports what it cost.

mod bots;
mod compare;
mod run;
mod server;
mod workload;

use std::fmt::Write as _;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use puffkin_util::math::vector3::Vector3;
use serde::Serialize;

use crate::compare::{Comparison, MIN_PAIRS, Verdict};
use crate::run::{Metrics, RunOptions, RunResult};
use crate::workload::Workload;

#[derive(Parser)]
#[command(about = "Measures server builds with bots on a disposable world")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Profiles one build and says where the time went.
    Run {
        /// Server binary. Build it with `--profile profiling` to get function names.
        #[arg(long)]
        server: PathBuf,
        #[arg(long, value_enum, default_value_t = Capture::Cpu)]
        capture: Capture,
        #[command(flatten)]
        shared: Shared,
    },
    /// Alternates two builds and says whether the candidate is better.
    Compare {
        #[arg(long)]
        base: PathBuf,
        #[arg(long)]
        candidate: PathBuf,
        /// Runs of each build.
        #[arg(long, default_value_t = 6)]
        runs: usize,
        #[command(flatten)]
        shared: Shared,
    },
}

#[derive(Args)]
struct Shared {
    #[arg(long, value_enum)]
    workload: Workload,
    /// Number of players. Each workload has its own default.
    #[arg(long)]
    bots: Option<usize>,
    /// Measured time per run.
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=600))]
    seconds: u32,
    /// Time between building the scene and measuring.
    #[arg(long, default_value_t = 10)]
    warmup: u32,
    #[arg(long, default_value = "8")]
    view_distance: NonZero<u8>,
    /// File with settings to add to the server's `puffkin.toml`.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Console command to run before the bots join. Can be given more than once.
    #[arg(long = "command")]
    commands: Vec<String>,
    /// Schematic for the `farm` workload. Can be given more than once.
    #[arg(long = "schematic", required_if_eq("workload", "farm"))]
    schematics: Vec<PathBuf>,
    /// Lever or button of the farms to use, as x,y,z from their lowest corner. Can be given more
    /// than once.
    #[arg(long = "switch", value_parser = parse_position)]
    switches: Vec<Vector3<i32>>,
    /// Folder for results.json, the reports and the server logs.
    #[arg(long, default_value = "target/puffkin-perf")]
    out: PathBuf,
}

fn parse_position(text: &str) -> Result<Vector3<i32>, String> {
    let numbers: Result<Vec<i32>, _> = text.split(',').map(str::parse).collect();
    match numbers.as_deref() {
        Ok([x, y, z]) => Ok(Vector3::new(*x, *y, *z)),
        _ => Err("expected three numbers like 5,10,18".to_owned()),
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Capture {
    /// Sample every thread.
    Cpu,
    /// Also record where memory is allocated. Slower.
    Alloc,
    /// Only tick, phase and thread times.
    Ticks,
}

impl Capture {
    const fn command_word(self) -> &'static str {
        match self {
            Self::Cpu => "",
            Self::Alloc => "alloc",
            Self::Ticks => "ticks",
        }
    }
}

impl Shared {
    fn options(&self, capture: Capture) -> Result<RunOptions, String> {
        let config = match &self.config {
            Some(file) => std::fs::read_to_string(file)
                .map_err(|error| format!("Could not read {}: {error}", file.display()))?,
            None => String::new(),
        };
        Ok(RunOptions {
            workload: self.workload,
            bots: self.bots.unwrap_or_else(|| self.workload.default_bots()),
            seconds: self.seconds,
            warmup: self.warmup,
            view_distance: self.view_distance,
            config,
            commands: self.commands.clone(),
            schematics: self.schematics.clone(),
            switches: self.switches.clone(),
            mode: capture.command_word(),
        })
    }
}

#[derive(Serialize)]
struct CompareResult {
    workload: Workload,
    /// Whether every run was healthy and both builds did the same work.
    valid: bool,
    problems: Vec<String>,
    comparisons: Vec<Comparison>,
    pairs: Vec<(RunResult, RunResult)>,
}

#[expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "the results go to stdout and progress to stderr"
)]
#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match &cli.command {
        Command::Run {
            server,
            capture,
            shared,
        } => run_once(server, *capture, shared).await,
        Command::Compare {
            base,
            candidate,
            runs,
            shared,
        } => compare_builds(base, candidate, *runs, shared).await,
    };
    match result {
        Ok((text, valid)) => {
            println!("{text}");
            if valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// The server runs in another folder, so its path has to be absolute.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path)
        .ok()
        .filter(|path| path.is_file())
        .ok_or_else(|| format!("There is no server at {}", path.display()))
}

fn save(result: &impl Serialize, folder: &Path) -> Result<(), String> {
    let text = serde_json::to_string_pretty(result).map_err(|error| error.to_string())?;
    std::fs::write(folder.join("results.json"), text)
        .map_err(|error| format!("Could not write the results: {error}"))
}

async fn run_once(
    server: &Path,
    capture: Capture,
    shared: &Shared,
) -> Result<(String, bool), String> {
    let result = run::run(&absolute(server)?, &shared.options(capture)?, &shared.out).await?;
    save(&result, &shared.out)?;
    let mut text = std::fs::read_to_string(shared.out.join("report.md"))
        .map_err(|error| format!("Could not read the report: {error}"))?;
    let _ = write!(
        text,
        "\nChunks sent: {:.1} per second\nFiles: {}\n",
        result.metrics.chunks_per_second,
        shared.out.display()
    );
    write_problems(&mut text, &result.problems);
    Ok((text, result.valid))
}

#[expect(clippy::print_stderr, reason = "a comparison takes minutes")]
async fn compare_builds(
    base: &Path,
    candidate: &Path,
    runs: usize,
    shared: &Shared,
) -> Result<(String, bool), String> {
    if runs < MIN_PAIRS {
        return Err(format!("A comparison needs at least {MIN_PAIRS} runs"));
    }
    let (base, candidate) = (absolute(base)?, absolute(candidate)?);
    let options = shared.options(Capture::Ticks)?;
    let mut pairs = Vec::with_capacity(runs);
    for pair in 0..runs {
        let folder = |build: &str| shared.out.join(format!("{build}-{pair}"));
        // Swapping the order keeps a warming machine from favoring one build.
        let (first, second);
        if pair.is_multiple_of(2) {
            first = run::run(&base, &options, &folder("base")).await?;
            second = run::run(&candidate, &options, &folder("candidate")).await?;
            pairs.push((first, second));
        } else {
            first = run::run(&candidate, &options, &folder("candidate")).await?;
            second = run::run(&base, &options, &folder("base")).await?;
            pairs.push((second, first));
        }
        if let Some((base, candidate)) = pairs.last() {
            eprintln!(
                "Pair {} of {runs}: {:.3} ms against {:.3} ms per tick",
                pair + 1,
                base.metrics.mean_tick_ms,
                candidate.metrics.mean_tick_ms
            );
        }
    }

    let metrics: Vec<(Metrics, Metrics)> = pairs
        .iter()
        .map(|(base, candidate)| (base.metrics, candidate.metrics))
        .collect();
    let mut problems = compare::work_problems(&metrics);
    for (index, (base, candidate)) in pairs.iter().enumerate() {
        for (build, run) in [("base", base), ("candidate", candidate)] {
            problems.extend(
                run.problems
                    .iter()
                    .map(|problem| format!("{build}-{index}: {problem}")),
            );
        }
    }
    let result = CompareResult {
        workload: shared.workload,
        valid: problems.is_empty(),
        problems,
        comparisons: compare::compare(&metrics),
        pairs,
    };
    save(&result, &shared.out)?;
    Ok((comparison_text(&result), result.valid))
}

fn comparison_text(result: &CompareResult) -> String {
    let mut text = String::from(
        "| Metric | Base | Candidate | Change | 99% interval | Candidate is |\n| --- | --- | --- | --- | --- | --- |\n",
    );
    for comparison in &result.comparisons {
        let verdict = match comparison.verdict {
            Verdict::Better => "better",
            Verdict::Worse => "worse",
            Verdict::Inconclusive => "inconclusive",
        };
        let _ = writeln!(
            text,
            "| {} | {:.3} | {:.3} | {:+.1}% | {:+.1}% to {:+.1}% | {verdict} |",
            comparison.metric,
            comparison.base_median,
            comparison.candidate_median,
            comparison.change * 100.0,
            comparison.interval.0 * 100.0,
            comparison.interval.1 * 100.0,
        );
    }
    write_problems(&mut text, &result.problems);
    text
}

fn write_problems(text: &mut String, problems: &[String]) {
    if problems.is_empty() {
        return;
    }
    text.push_str("\nThis result is not valid:\n");
    for problem in problems {
        let _ = writeln!(text, "- {problem}");
    }
}
