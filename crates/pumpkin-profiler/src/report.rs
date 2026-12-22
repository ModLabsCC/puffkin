//! Turns a recording into JSON, a Markdown summary and an HTML page.

mod tree;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::Duration;

use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::capture::{Recording, Sample};
use crate::cost::{Cost, CostKind};
use crate::scope::{Phase, Tag, WorldId};
use crate::stats::{ProcessUsage, SlowTick, TickHistory, TickSummary};
use crate::symbols::Symbols;
use tree::{Frames, Tree};
pub use tree::{Node, TreeReport};

/// Raised when a field changes meaning or disappears.
pub const SCHEMA: u32 = 1;

const MAX_FUNCTIONS: usize = 200;
const MAX_COSTS: usize = 50;
const SUMMARY_ROWS: usize = 15;
const MIB: f64 = 1024.0 * 1024.0;

/// What the profiler cannot know by itself.
#[derive(Default)]
pub struct Context {
    pub server: ServerInfo,
    /// Why the capture ran.
    pub reason: String,
    /// Tick budget in milliseconds.
    pub tick_budget_ms: f64,
    /// Keep only samples from ticks that took at least this long.
    pub slow_only: Option<Duration>,
    pub worlds: Vec<WorldInfo>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerInfo {
    pub version: String,
    pub commit: String,
    pub build: String,
    pub minecraft: String,
    pub os: String,
    pub arch: String,
    pub cpus: usize,
    /// Seconds since the Unix epoch.
    pub time: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldInfo {
    pub name: String,
    pub players: usize,
    pub entities: usize,
    pub entity_types: BTreeMap<String, usize>,
    pub block_entities: usize,
    /// Block ticks that wait for their turn.
    pub scheduled_blocks: usize,
    pub loaded_chunks: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CaptureInfo {
    pub reason: String,
    pub seconds: f64,
    /// Missing when the capture only measured and took no samples.
    pub interval_ms: Option<f64>,
    pub samples: usize,
    /// Set when only ticks at least this long were kept.
    pub slow_only_ms: Option<f64>,
    /// Ticks the samples come from when `slow_only_ms` is set.
    pub slow_ticks: Option<usize>,
    /// Share of code addresses with a function name, from 0 to 1.
    pub symbol_coverage: f64,
    /// CPU the profiler itself used, in cores.
    pub profiler_cores: f64,
    pub dropped_allocation_samples: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThreadReport {
    pub name: String,
    pub id: u64,
    /// From the operating system, so it includes time the samples missed.
    pub cpu_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PhaseReport {
    pub world: String,
    pub phase: String,
    /// Time the world's tick spent in the phase.
    pub wall_ms: f64,
    pub wall_ms_per_tick: f64,
    /// Sampled CPU time of all threads working for the phase.
    pub cpu_ms: f64,
    /// Sampled time threads marked with the phase were blocked.
    pub wait_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FunctionReport {
    pub name: String,
    pub location: Option<String>,
    /// CPU time in the function itself.
    pub self_cpu_ms: f64,
    /// CPU time in the function and everything it calls.
    pub total_cpu_ms: f64,
    /// The threads, world and phase with most of `total_cpu_ms`.
    pub hottest_in: String,
    /// That place's share of `total_cpu_ms`, from 0 to 1.
    pub hottest_share: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CostReport {
    pub kind: String,
    pub name: String,
    pub count: u64,
    pub ms: f64,
    pub mean_us: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChunkReport {
    pub world: String,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocationReport {
    pub total_bytes: u64,
    pub bytes_per_second: f64,
    /// Functions that allocated, the largest own amount first.
    pub functions: Vec<AllocatingFunction>,
    pub tree: TreeReport,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllocatingFunction {
    pub name: String,
    pub location: Option<String>,
    /// Asked for by the function itself or by the standard library on its behalf.
    pub own_bytes: u64,
    /// Including the functions it called.
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub schema: u32,
    pub server: ServerInfo,
    pub capture: CaptureInfo,
    pub tick_budget_ms: f64,
    pub ticks: TickSummary,
    pub slowest_ticks: Vec<SlowTick>,
    pub process: ProcessUsage,
    pub worlds: Vec<WorldInfo>,
    pub phases: Vec<PhaseReport>,
    pub threads: Vec<ThreadReport>,
    pub functions: Vec<FunctionReport>,
    pub costs: Vec<CostReport>,
    pub chunks: Vec<ChunkReport>,
    pub allocations: Option<AllocationReport>,
    /// Sampled stacks, by thread group, then world and phase, then function.
    pub cpu: TreeReport,
}

#[derive(Default)]
struct FunctionTotals {
    self_micros: u64,
    total_micros: u64,
    places: FxHashMap<usize, u64>,
}

/// The common name of threads that only differ in their number.
fn thread_group(name: &str) -> &str {
    let group = name
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .trim_end_matches(['-', '#', ' ', '_']);
    match group {
        "" | "thread" => "unnamed threads",
        group => group,
    }
}

fn tag_name(tag: Tag) -> Option<String> {
    if tag.is_none() {
        return None;
    }
    if tag.world() == WorldId::NONE {
        return Some(tag.phase().name().to_owned());
    }
    Some(format!("{} / {}", tag.world().name(), tag.phase().name()))
}

fn millis(micros: u64) -> f64 {
    micros as f64 / 1e3
}

impl Report {
    #[must_use]
    pub fn build(recording: &Recording, history: &TickHistory, context: &Context) -> Self {
        let (started_ns, ended_ns) = recording.span();
        let seconds = (ended_ns - started_ns) as f64 / 1e9;
        let spans = context
            .slow_only
            .map(|min| history.slow_spans(started_ns, min));
        let is_kept = |sample: &&Sample| {
            spans.as_ref().is_none_or(|spans| {
                let after = spans.partition_point(|(_, end)| *end < sample.at_ns);
                spans
                    .get(after)
                    .is_some_and(|(start, _)| *start <= sample.at_ns)
            })
        };

        let mut frames = Frames::new(Symbols::default());
        let mut cpu = Tree::default();
        let mut functions: FxHashMap<usize, FunctionTotals> = FxHashMap::default();
        let mut phase_samples: FxHashMap<Tag, (u64, u64)> = FxHashMap::default();
        let mut samples = 0;

        // Most samples repeat a stack, so names are looked up once per distinct one.
        let mut grouped: FxHashMap<(u32, Tag, &str), (u64, u64)> = FxHashMap::default();
        for sample in recording.samples.iter().filter(is_kept) {
            samples += 1;
            let group = thread_group(&recording.threads[sample.thread as usize].name);
            let time = grouped
                .entry((sample.stack, sample.tag, group))
                .or_default();
            let phase = phase_samples.entry(sample.tag).or_default();
            let micros = u64::from(sample.micros);
            if sample.waiting {
                time.1 += micros;
                phase.1 += micros;
            } else {
                time.0 += micros;
                phase.0 += micros;
            }
        }
        for ((stack, tag, group), (running, waiting)) in grouped {
            let tag = tag_name(tag);
            let place = tag
                .as_ref()
                .map_or_else(|| group.to_owned(), |tag| format!("{group} / {tag}"));
            let place = frames.label(&place);
            let mut path = vec![frames.label(group)];
            path.extend(tag.map(|tag| frames.label(&tag)));
            let prefix = path.len();
            frames.append(&recording.stacks[stack as usize], &mut path);
            cpu.add(&path, [running, waiting]);

            if running == 0 {
                continue;
            }
            let called = &path[prefix..];
            if let Some(leaf) = called.last() {
                functions.entry(*leaf).or_default().self_micros += running;
            }
            for (index, function) in called.iter().enumerate() {
                // Recursion must not count the same time twice.
                if called[..index].contains(function) {
                    continue;
                }
                let totals = functions.entry(*function).or_default();
                totals.total_micros += running;
                *totals.places.entry(place).or_default() += running;
            }
        }

        let ticks = history.summary_between(started_ns, ended_ns);
        let allocations = recording
            .allocations
            .as_ref()
            .map(|stacks| allocation_report(stacks, recording, &mut frames, seconds));
        let functions = function_reports(functions, &frames);
        let cpu = cpu.finish(&frames);

        Self {
            schema: SCHEMA,
            server: context.server.clone(),
            capture: CaptureInfo {
                reason: context.reason.clone(),
                seconds,
                interval_ms: recording
                    .interval
                    .map(|interval| interval.as_secs_f64() * 1e3),
                samples,
                slow_only_ms: context.slow_only.map(|min| min.as_secs_f64() * 1e3),
                slow_ticks: spans.map(|spans| spans.len()),
                symbol_coverage: frames.coverage(),
                profiler_cores: recording.sampler_cpu.as_secs_f64() / seconds.max(f64::EPSILON),
                dropped_allocation_samples: recording.dropped_allocations,
            },
            tick_budget_ms: context.tick_budget_ms,
            ticks,
            slowest_ticks: history.slowest(),
            process: recording.usage,
            worlds: context.worlds.clone(),
            phases: phase_reports(recording, &phase_samples, ticks.ticks),
            threads: thread_reports(recording),
            functions,
            costs: cost_reports(recording),
            chunks: chunk_reports(recording),
            allocations,
            cpu,
        }
    }

    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }

    /// A page that needs no other file and no network access.
    pub fn to_html(&self) -> serde_json::Result<String> {
        const TEMPLATE: &str = include_str!("report/page.html");
        // Escaping `<` keeps names such as `</script>` inside the script element.
        let json = self.to_json()?.replace('<', "\\u003c");
        Ok(TEMPLATE.replacen("\"REPORT_JSON\"", &json, 1))
    }

    /// The ranking a reader needs first, short enough for a prompt or a chat message.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut text = String::new();
        // Writing to a string cannot fail.
        let _ = self
            .write_overview(&mut text)
            .and_then(|()| self.write_functions(&mut text))
            .and_then(|()| self.write_costs(&mut text));
        text
    }

    fn write_overview(&self, out: &mut String) -> std::fmt::Result {
        let ticks = &self.ticks;
        writeln!(out, "# Profile: {}\n", self.capture.reason)?;
        writeln!(
            out,
            "Blazekin {} ({}, {}), Minecraft {}, {} {}, {} CPUs. {:.1} s, {} samples.\n",
            self.server.version,
            self.server.commit,
            self.server.build,
            self.server.minecraft,
            self.server.os,
            self.server.arch,
            self.server.cpus,
            self.capture.seconds,
            self.capture.samples,
        )?;
        if let (Some(limit), Some(count)) = (self.capture.slow_only_ms, self.capture.slow_ticks) {
            writeln!(
                out,
                "Samples only cover the {count} ticks of at least {limit} ms: functions, the flame graph and the CPU and blocked time of phases. Everything else covers all ticks.\n"
            )?;
        }
        if self.capture.interval_ms.is_some() && self.capture.symbol_coverage < 0.8 {
            writeln!(
                out,
                "Only {:.0}% of code addresses have names. Keep the build's symbol file next to the server binary.\n",
                self.capture.symbol_coverage * 100.0
            )?;
        }
        writeln!(
            out,
            "- TPS {:.2}, tick mean {:.2} ms, median {:.2}, p95 {:.2}, p99 {:.2}, max {:.2} (budget {:.0} ms)",
            ticks.tps,
            ticks.mean_ms,
            ticks.median_ms,
            ticks.p95_ms,
            ticks.p99_ms,
            ticks.max_ms,
            self.tick_budget_ms
        )?;
        writeln!(
            out,
            "- CPU {:.2} cores, of which the profiler {:.2}",
            self.process.cpu_cores, self.capture.profiler_cores
        )?;
        if let (Some(memory), Some(peak)) =
            (self.process.memory_bytes, self.process.peak_memory_bytes)
        {
            writeln!(
                out,
                "- RAM {:.0} MiB, peak {:.0} MiB",
                memory as f64 / MIB,
                peak as f64 / MIB
            )?;
        }

        writeln!(out, "\n## Tick phases\n")?;
        writeln!(
            out,
            "| World | Phase | Wall ms/tick | CPU ms | Blocked ms |\n| --- | --- | ---: | ---: | ---: |"
        )?;
        for phase in self.phases.iter().take(SUMMARY_ROWS) {
            writeln!(
                out,
                "| {} | {} | {:.3} | {:.0} | {:.0} |",
                phase.world, phase.phase, phase.wall_ms_per_tick, phase.cpu_ms, phase.wait_ms
            )?;
        }

        writeln!(out, "\n## Threads by CPU\n")?;
        let groups = self.thread_groups().into_iter();
        for (name, count, cpu_ms) in groups.filter(|group| group.2 >= 0.5).take(SUMMARY_ROWS) {
            write!(
                out,
                "- {name} ({count}): {cpu_ms:.0} ms, {:.2} cores",
                cpu_ms / 1e3 / self.capture.seconds.max(f64::EPSILON)
            )?;
            if self.capture.interval_ms.is_some() {
                write!(out, ", {:.0} ms sampled", self.sampled_ms(&name))?;
            }
            writeln!(out)?;
        }
        Ok(())
    }

    fn write_functions(&self, out: &mut String) -> std::fmt::Result {
        if self.functions.is_empty() {
            return Ok(());
        }
        for (title, by_self) in [
            ("Functions by own CPU time", true),
            ("Functions by CPU time with callees", false),
        ] {
            let mut functions: Vec<_> = self.functions.iter().collect();
            if by_self {
                functions.sort_by(|a, b| b.self_cpu_ms.total_cmp(&a.self_cpu_ms));
            } else {
                functions.sort_by(|a, b| b.total_cpu_ms.total_cmp(&a.total_cpu_ms));
            }
            writeln!(out, "\n## {title}\n")?;
            writeln!(
                out,
                "| Own ms | Total ms | Function | Mostly in |\n| ---: | ---: | --- | --- |"
            )?;
            for function in functions.into_iter().take(SUMMARY_ROWS) {
                writeln!(
                    out,
                    "| {:.0} | {:.0} | `{}` {} | {} ({:.0}%) |",
                    function.self_cpu_ms,
                    function.total_cpu_ms,
                    function.name.replace('|', "\\|"),
                    function.location.as_deref().unwrap_or_default(),
                    function.hottest_in,
                    function.hottest_share * 100.0
                )?;
            }
        }

        Ok(())
    }

    fn write_costs(&self, out: &mut String) -> std::fmt::Result {
        if !self.costs.is_empty() {
            writeln!(out, "\n## Entities and blocks\n")?;
            for cost in self.costs.iter().take(SUMMARY_ROWS) {
                writeln!(
                    out,
                    "- {} {}: {:.1} ms, {} ticks, {:.1} µs each",
                    cost.kind, cost.name, cost.ms, cost.count, cost.mean_us
                )?;
            }
        }
        if !self.chunks.is_empty() {
            writeln!(out, "\n## Hottest chunks\n")?;
            for chunk in self.chunks.iter().take(5) {
                writeln!(
                    out,
                    "- {} chunk {} {}: {:.1} ms",
                    chunk.world, chunk.chunk_x, chunk.chunk_z, chunk.ms
                )?;
            }
        }
        if let Some(allocations) = &self.allocations {
            writeln!(
                out,
                "\n## Allocations: {:.1} MiB/s\n",
                allocations.bytes_per_second / MIB
            )?;
            writeln!(
                out,
                "| Own MiB | Total MiB | Function |\n| ---: | ---: | --- |"
            )?;
            for function in allocations.functions.iter().take(SUMMARY_ROWS) {
                writeln!(
                    out,
                    "| {:.1} | {:.1} | `{}` {} |",
                    function.own_bytes as f64 / MIB,
                    function.total_bytes as f64 / MIB,
                    function.name.replace('|', "\\|"),
                    function.location.as_deref().unwrap_or_default()
                )?;
            }
        }

        writeln!(out, "\n## Slowest ticks\n")?;
        for tick in self.slowest_ticks.iter().take(5) {
            let phases: Vec<_> = tick
                .phases
                .iter()
                .take(3)
                .map(|phase| format!("{} {} {:.1}", phase.world, phase.phase, phase.ms))
                .collect();
            writeln!(
                out,
                "- tick {}: {:.1} ms ({})",
                tick.tick,
                tick.ms,
                phases.join(", ")
            )?;
        }
        Ok(())
    }

    /// CPU time in the samples of a thread group.
    fn sampled_ms(&self, thread_group: &str) -> f64 {
        let is_group = |node: &&Node| {
            node.p.is_none() && self.cpu.names[node.n as usize].as_str() == thread_group
        };
        let micros: u64 = self.cpu.nodes.iter().filter(is_group).map(|n| n.v).sum();
        micros as f64 / 1e3
    }

    /// Threads merged by name, as `(name, threads, CPU milliseconds)`, busiest first.
    #[must_use]
    pub fn thread_groups(&self) -> Vec<(String, usize, f64)> {
        let mut groups: FxHashMap<&str, (usize, f64)> = FxHashMap::default();
        for thread in &self.threads {
            let group = groups.entry(thread_group(&thread.name)).or_default();
            group.0 += 1;
            group.1 += thread.cpu_ms;
        }
        let mut groups: Vec<_> = groups
            .into_iter()
            .map(|(name, (count, cpu_ms))| (name.to_owned(), count, cpu_ms))
            .collect();
        groups.sort_by(|a, b| b.2.total_cmp(&a.2));
        groups
    }
}

fn function_reports(
    functions: FxHashMap<usize, FunctionTotals>,
    frames: &Frames,
) -> Vec<FunctionReport> {
    let mut functions: Vec<_> = functions.into_iter().collect();
    // Keep the top of both rankings.
    let mut kept: Vec<usize> = Vec::new();
    for key in [
        (|totals: &FunctionTotals| totals.self_micros) as fn(&FunctionTotals) -> u64,
        |totals| totals.total_micros,
    ] {
        functions.sort_unstable_by_key(|(id, totals)| (std::cmp::Reverse(key(totals)), *id));
        kept.extend(functions.iter().take(MAX_FUNCTIONS / 2).map(|(id, _)| *id));
    }
    functions
        .into_iter()
        .filter(|(id, _)| kept.contains(id))
        .map(|(id, totals)| {
            let (place, micros) = totals
                .places
                .into_iter()
                .max_by_key(|(place, micros)| (*micros, *place))
                .unwrap_or_default();
            FunctionReport {
                name: frames.name(id).to_owned(),
                location: frames.location(id).map(str::to_owned),
                self_cpu_ms: millis(totals.self_micros),
                total_cpu_ms: millis(totals.total_micros),
                hottest_in: frames.name(place).to_owned(),
                hottest_share: micros as f64 / totals.total_micros.max(1) as f64,
            }
        })
        .collect()
}

fn phase_reports(
    recording: &Recording,
    samples: &FxHashMap<Tag, (u64, u64)>,
    ticks: usize,
) -> Vec<PhaseReport> {
    let mut wall: FxHashMap<Tag, u64> = recording
        .phases
        .since(&recording.phases_before)
        .map(|(world, phase, nanos)| (Tag::new(world, phase), nanos))
        .collect();
    let mut phases: Vec<_> = samples
        .iter()
        .map(|(tag, time)| (*tag, wall.remove(tag).unwrap_or(0), *time))
        .collect();
    phases.extend(wall.into_iter().map(|(tag, nanos)| (tag, nanos, (0, 0))));
    phases.sort_by_key(|(tag, nanos, (running, _))| {
        // Work outside the tick can use the most CPU, but never delays the tick directly.
        (
            tag.phase() == Phase::None,
            std::cmp::Reverse(*nanos),
            std::cmp::Reverse(*running),
        )
    });
    phases
        .into_iter()
        .map(|(tag, nanos, (running, waiting))| {
            let wall_ms = nanos as f64 / 1e6;
            PhaseReport {
                world: tag.world().name(),
                phase: tag.phase().name().to_owned(),
                wall_ms,
                wall_ms_per_tick: wall_ms / ticks.max(1) as f64,
                cpu_ms: millis(running),
                wait_ms: millis(waiting),
            }
        })
        .collect()
}

fn thread_reports(recording: &Recording) -> Vec<ThreadReport> {
    let mut threads: Vec<_> = recording
        .threads
        .iter()
        .map(|thread| ThreadReport {
            name: thread.name.clone(),
            id: thread.id,
            cpu_ms: thread.cpu.as_secs_f64() * 1e3,
        })
        .collect();
    threads.sort_by(|a, b| b.cpu_ms.total_cmp(&a.cpu_ms));
    threads
}

fn cost_reports(recording: &Recording) -> Vec<CostReport> {
    let mut costs: Vec<_> = recording.costs.types.iter().collect();
    costs.sort_by_key(|(_, cost)| std::cmp::Reverse(cost.nanos));
    costs
        .into_iter()
        .take(MAX_COSTS)
        .map(|((kind, name), Cost { count, nanos })| CostReport {
            kind: match kind {
                CostKind::Entity => "entity",
                CostKind::BlockEntity => "block entity",
                CostKind::ScheduledBlock => "scheduled block",
            }
            .to_owned(),
            name: (*name).to_owned(),
            count: *count,
            ms: *nanos as f64 / 1e6,
            mean_us: *nanos as f64 / 1e3 / (*count).max(1) as f64,
        })
        .collect()
}

fn chunk_reports(recording: &Recording) -> Vec<ChunkReport> {
    let mut chunks: Vec<_> = recording.costs.chunks.iter().collect();
    chunks.sort_by_key(|(_, cost)| std::cmp::Reverse(cost.nanos));
    chunks
        .into_iter()
        .take(MAX_COSTS)
        .map(|((world, x, z), cost)| ChunkReport {
            world: world.name(),
            chunk_x: *x,
            chunk_z: *z,
            ms: cost.nanos as f64 / 1e6,
        })
        .collect()
}

fn allocation_report(
    stacks: &FxHashMap<(Tag, u32), u64>,
    recording: &Recording,
    frames: &mut Frames,
    seconds: f64,
) -> AllocationReport {
    let mut tree = Tree::default();
    // Own and total bytes.
    let mut functions: FxHashMap<usize, [u64; 2]> = FxHashMap::default();
    for ((tag, stack), bytes) in stacks {
        let label = tag_name(*tag).unwrap_or_else(|| Phase::None.name().to_owned());
        let mut path = vec![frames.label(&label)];
        frames.append_allocation(&recording.stacks[*stack as usize], &mut path);
        tree.add(&path, [*bytes, 0]);
        for (index, function) in path.iter().enumerate().skip(1) {
            if !path[1..index].contains(function) {
                functions.entry(*function).or_default()[1] += bytes;
            }
        }
        if let Some(function) = frames.allocating_function(&path[1..]) {
            functions.entry(function).or_default()[0] += bytes;
        }
    }
    let total_bytes = stacks.values().sum::<u64>();
    let mut functions: Vec<_> = functions.into_iter().collect();
    functions.sort_unstable_by_key(|(id, bytes)| (std::cmp::Reverse(*bytes), *id));
    AllocationReport {
        total_bytes,
        bytes_per_second: total_bytes as f64 / seconds.max(f64::EPSILON),
        functions: functions
            .into_iter()
            .take(MAX_FUNCTIONS)
            .map(|(id, [own_bytes, total_bytes])| AllocatingFunction {
                name: frames.name(id).to_owned(),
                location: frames.location(id).map(str::to_owned),
                own_bytes,
                total_bytes,
            })
            .collect(),
        tree: tree.finish(frames),
    }
}

#[cfg(test)]
mod tests {
    use super::thread_group;

    #[test]
    fn numbered_threads_share_a_group() {
        assert_eq!(thread_group("Simulation-12"), "Simulation");
        assert_eq!(thread_group("tokio-rt-worker"), "tokio-rt-worker");
        assert_eq!(thread_group("thread-4242"), "unnamed threads");
    }
}
