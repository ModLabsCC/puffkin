//! Describes what a server was doing when something went wrong.

use std::{fmt::Write as _, path::Path, time::Duration};

use puffkin_core::server::{
    Server,
    profiler::{RECENT, tick_budget_ms, world_infos},
};
use puffkin_profiler::{
    report::{Report, WorldInfo},
    stats::{ProcessUsage, SlowTick, TickSummary},
    storage,
};
use sentry::protocol::{Context, Map, Value};
use sysinfo::{MemoryRefreshKind, RefreshKind, System};

type Contexts = Map<String, Context>;

/// Sentry cuts long lists, and the first entries are what stands out.
const LIST_ROWS: usize = 10;
/// How many phases of a slow tick and entity types of a world to name.
const DETAILS: usize = 3;
const MIB: f64 = 1024.0 * 1024.0;

/// Takes locks, so call it from a thread that cannot hold any of them.
pub fn now(server: &Server, uptime: Duration) -> Contexts {
    let profiler = &server.profiler;
    let mut phases = profiler.phase_times();
    phases.sort_by(|(.., a), (.., b)| b.total_cmp(a));
    let phases = phases
        .into_iter()
        .map(|(world, phase, ms)| format!("{} / {}: {ms:.1} ms/s", world.name(), phase.name()));

    let mut performance = performance(
        &profiler.ticks(RECENT),
        tick_budget_ms(server),
        profiler.usage(),
        &profiler.slowest_ticks(),
        uptime,
    );
    performance.insert("phases".into(), list(phases));
    contexts(performance, &world_infos(server))
}

pub fn during_lag(report: &Report, uptime: Duration) -> Contexts {
    let phases = report.phases.iter().map(|phase| {
        format!(
            "{} / {}: {:.2} ms/tick, {:.0} ms CPU, {:.0} ms blocked",
            phase.world, phase.phase, phase.wall_ms_per_tick, phase.cpu_ms, phase.wait_ms
        )
    });
    let mut functions: Vec<_> = report.functions.iter().collect();
    functions.sort_by(|a, b| b.self_cpu_ms.total_cmp(&a.self_cpu_ms));
    let functions = functions.into_iter().map(|function| {
        format!(
            "{:.0} ms {}, mostly in {}",
            function.self_cpu_ms, function.name, function.hottest_in
        )
    });
    let costs = report.costs.iter().map(|cost| {
        format!(
            "{:.0} ms {} {} x {}",
            cost.ms, cost.kind, cost.name, cost.count
        )
    });

    let mut performance = performance(
        &report.ticks,
        report.tick_budget_ms,
        report.process,
        &report.slowest_ticks,
        uptime,
    );
    performance.insert("reason".into(), report.capture.reason.clone().into());
    performance.insert("phases".into(), list(phases));
    performance.insert("functions".into(), list(functions));
    performance.insert("entities_and_blocks".into(), list(costs));
    contexts(performance, &report.worlds)
}

fn contexts(performance: Map<String, Value>, worlds: &[WorldInfo]) -> Contexts {
    let worlds = worlds
        .iter()
        .map(|world| (world.name.clone(), describe_world(world).into()))
        .collect();
    Map::from([
        ("Performance".to_owned(), Context::Other(performance)),
        ("Worlds".to_owned(), Context::Other(worlds)),
    ])
}

fn performance(
    ticks: &TickSummary,
    tick_limit_ms: f64,
    usage: ProcessUsage,
    slowest: &[SlowTick],
    uptime: Duration,
) -> Map<String, Value> {
    let mebibytes = |bytes: u64| number(bytes as f64 / MIB);
    let storage = storage(Path::new("."));
    let values = [
        ("uptime_seconds", Some(uptime.as_secs().into())),
        ("tps", Some(number(ticks.tps))),
        ("tick_mean_ms", Some(number(ticks.mean_ms))),
        ("tick_max_ms", Some(number(ticks.max_ms))),
        ("tick_limit_ms", Some(number(tick_limit_ms))),
        ("cpu_cores", Some(number(usage.cpu_cores))),
        (
            "machine_cpu_percent",
            usage.system_cpu.map(|share| number(share * 100.0)),
        ),
        ("ram_mib", usage.memory_bytes.map(mebibytes)),
        ("ram_peak_mib", usage.peak_memory_bytes.map(mebibytes)),
        ("ram_limit_mib", memory_limit().map(mebibytes)),
        (
            "storage_free_mib",
            storage.map(|storage| mebibytes(storage.free_bytes)),
        ),
        (
            "storage_total_mib",
            storage.map(|storage| mebibytes(storage.total_bytes)),
        ),
        ("slowest_ticks", Some(list(slowest.iter().map(slow_tick)))),
    ];
    values
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?)))
        .collect()
}

/// What the container may use, or else what the machine has.
fn memory_limit() -> Option<u64> {
    let ram = RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram());
    let system = System::new_with_specifics(ram).ok()?;
    let limit = system.cgroup_limits().map(|limits| limits.total_memory);
    Some(limit.unwrap_or_else(|| system.total_memory()))
}

fn slow_tick(tick: &SlowTick) -> String {
    let mut text = format!("{:.1} ms, {:.0} s ago", tick.ms, tick.seconds_ago);
    for phase in tick.phases.iter().take(DETAILS) {
        // Writing to a string cannot fail.
        let _ = write!(
            text,
            ", {} / {} {:.1} ms",
            phase.world, phase.phase, phase.ms
        );
    }
    text
}

fn describe_world(world: &WorldInfo) -> String {
    let mut text = format!(
        "{} players, {} chunks, {} block entities, {} scheduled blocks, {} entities",
        world.players,
        world.loaded_chunks,
        world.block_entities,
        world.scheduled_blocks,
        world.entities
    );
    let mut types: Vec<_> = world.entity_types.iter().collect();
    types.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
    for (name, count) in types.into_iter().take(DETAILS) {
        let _ = write!(text, ", {count} x {name}");
    }
    text
}

fn list(entries: impl Iterator<Item = String>) -> Value {
    entries.take(LIST_ROWS).collect()
}

/// Two decimals are enough to read.
fn number(value: f64) -> Value {
    ((value * 100.0).round() / 100.0).into()
}
