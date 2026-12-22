# Built-in profiler: design

## Why

Blazekin needs measurements that say what is slow and what causes it, for people running servers and for AI agents that optimize the code and have to prove a change helped. `/tps` derives TPS from the mean tick time, `/perf` and `/debug` only count ticks, and the hosting benchmarks report totals without causes.

## Goals

- Counted TPS, tick time percentiles, CPU per thread, RAM, and time per world and tick phase, always on.
- On-demand sampling of every thread, with time attributed to functions, threads, worlds and phases, plus entity and block types and hot chunks.
- In-game admin commands, including a live on-screen monitor.
- Automatic capture when a live server lags, with a cooldown and a file limit.
- One command that starts a disposable server, applies a workload with bots and writes machine-readable results, and a compare mode for two builds.
- Works in release builds on Windows and Linux (x86-64, and arm64 on Linux). Other targets keep the stats and refuse sampling with a clear message.

Non-goals: uploading reports anywhere, profiling inside Wasm guests, tracking live heap objects.

Anti-goals: a profiler that can deadlock or crash a live server, a comparison that calls noise a speedup, a run that looks faster because it did less work.

## Approaches

1. **External tools (samply, perf, WPR).** No code, but they need admin rights or kernel settings, know nothing about ticks, worlds or phases, and hosts cannot use them.
2. **Tracing spans everywhere.** Precise phases, but only shows what somebody instrumented, and the spans cost time in hot loops.
3. **Chosen: in-process sampler plus a few phase markers.** Finds unexpected hot functions, attributes them to a world and phase, and costs almost nothing while stopped.

## Design

**`crates/pumpkin-profiler`** has no dependency on game code.

- `scope`: a thread-local tag (world, phase) mirrored in an atomic the sampler reads. Rayon steals work, so every parallel closure in the tick re-enters the tag of the tick that spawned it, and the guard restores the previous tag. Guards on the world tick thread also add wall time to per-world, per-phase counters.
- `stats`: ring of tick end times and durations. TPS is ticks counted in a window. A monitor thread reads process CPU, RSS and system CPU once a second and thread CPU every five.
- `sampler`: a thread wakes every 4 ms. Threads whose CPU clock did not advance are not touched, unless they carry a tag, in which case the stack counts as waiting. For the others it copies registers and stack while the thread is stopped (Windows: suspend; Linux: a signal handler), then unwinds the copy. Nothing allocates or locks while a thread is stopped. Each sample stands for the time since the previous round.
- `alloc`: a global allocator wrapper around the system allocator. Off, it costs one relaxed load. On, it records a stack every 512 KiB allocated per thread.
- `report`: JSON (versioned schema), a Markdown summary, and one self-contained HTML page with a flame graph.

**Core** adds the markers, `[profiler]` config, `/profiler`, the lag watcher and the monitor boss bar. `/tps` shows counted TPS.

| Command | Does |
| --- | --- |
| `/profiler start [seconds]`, `slow <ms>`, `alloc`, `stop`, `cancel`, `status` | Runs one capture and writes a report. `slow` keeps only ticks at or above the limit. |
| `/profiler health` | TPS, tick times, CPU, RAM |
| `/profiler threads`, `worlds` | Busiest threads; phase times and counts per world |
| `/profiler monitor` | Toggles a live boss bar for the player |

**Automatic capture** starts when mean tick time over five seconds exceeds the tick budget, at least 60 seconds after startup. Default 10 s capture, 10 min cooldown, 20 newest reports kept. It is on by default. A single spike is over before sampling can start, so the ten slowest ticks and their phases are always kept.

**`tools/pumpkin-perf`** runs the real server binary as a child process with bots in its own process. Workloads: `idle`, `explore`, `crowd`, `mobs`, `redstone`. A run is invalid if a bot disconnects, stalls or misses chunks. `compare` alternates the two builds, reports medians and a confidence interval for each metric, and answers faster, slower or inconclusive.

Windows drops function names without a symbol file, so release workflows keep and publish the `.pdb`. Local work uses `--profile profiling`.

## Plan

1. `pumpkin-profiler`: scope, stats, OS metrics. Unit tests for counted TPS windows, percentiles and nested tags.
2. Sampler, unwinder, allocator hook, symbolizer. Tests: a known busy function is found on a named thread; a blocked tagged thread shows as waiting; repeated captures under allocation pressure do not hang.
3. Report model, JSON, Markdown, HTML.
4. Core markers, config, commands, monitor, lag watcher.
5. `pumpkin-perf` run and compare. Tests for the verdict on identical, shifted and noisy inputs.
6. Real runs on Windows and Linux, overhead measurement, documentation, workflow symbols.

## Review focus

- Suspending a thread that holds the heap lock must not hang the server.
- Two captures started at once: the second is refused.
- Server stopped during a capture: shuts down normally.
- A report file name or player name in the HTML page must not inject markup.
- A player who leaves with the monitor on is forgotten.
