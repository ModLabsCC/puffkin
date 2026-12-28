# Profiling

Puffkin has a built-in profiler. It says how the server is doing, what uses the time and memory, and on which thread, in which world and in which part of the tick. Reports stay on the machine, unless `lag = true` under `[sentry]` sends the automatic ones to [Sentry](README.md#crash-reports).

## On a running server

All commands need operator level 4 or the permission `puffkin:command.profiler`.

| Command | Result |
| --- | --- |
| `/profiler monitor` | Shows or hides a live bar with TPS, tick time, CPU and RAM |
| `/profiler health` | TPS and tick times over 10 seconds, 1 minute and 15 minutes, CPU, RAM and the slowest tick. Opens a menu for Java players and prints text anywhere else |
| `/profiler threads` | The busiest threads |
| `/profiler worlds` | Players, entities, chunks and time per tick for each world |
| `/profiler start [seconds]` | Records a profile, 30 seconds by default and 600 at most |
| `/profiler start <seconds> slow <ms>` | Function times only cover ticks that took at least this long |
| `/profiler start <seconds> alloc` | Also records what allocates memory. This slows the server down |
| `/profiler start <seconds> ticks` | Measures ticks, phases and threads without sampling |
| `/profiler stop`, `cancel`, `status` | Ends the recording with or without a report, or shows its progress |

Each recording writes three files to `profiles/`: an HTML page with a flame graph, a Markdown summary and JSON for tools.

The server also records a profile by itself when ticks take longer than the tick rate allows for five seconds. These files end in `-lag`. The `[profiler]` section of `puffkin.toml` turns this off or changes its length, the pause between two recordings and how many are kept.

## Automated runs

`puffkin-perf` starts a server binary in a scratch folder with a fresh world, lets bots play a workload and writes the results. The server needs function names, so build it with the `profiling` profile. Its full link-time optimization needs over 30 GB of RAM, so turn that off. Use the same settings for every build you compare.

```sh
export CARGO_PROFILE_PROFILING_LTO=false CARGO_PROFILE_PROFILING_CODEGEN_UNITS=16
cargo build --profile profiling -p puffkin
cargo run --release -p puffkin-perf -- run \
  --server target/profiling/puffkin --workload mobs
```

On Windows the binary is `target/profiling/puffkin.exe`.

| Workload | Load |
| --- | --- |
| `idle` | 5 players who stand still |
| `explore` | 8 players who fly apart through new terrain |
| `crowd` | 50 players who walk close together |
| `mobs` | 300 mobs in a closed arena |
| `redstone` | 256 observer clocks and 512 hoppers |
| `farm` | One copy per bot of each `--schematic <file>` in an empty world |
| `dust` | 256 torch clocks with 15 dust and 1 repeater each |
| `repeaters` | 256 torch clocks with 20 repeaters and 4 dust each |
| `machine` | 59 layers of 64 rows with 63 repeaters each. Torch towers switch the rows, 8 clocks switch the towers |

The summary goes to stdout. `target/puffkin-perf/` gets `results.json`, the three report files and the server log. Use `--out` to choose another folder, and `--config` for a file with more settings for the server's `puffkin.toml`. A file with these lines measures [optimized redstone](docs/superpowers/specs/2026-12-26-optimized-redstone-design.md):

```toml
[world.redstone]
mode = "optimized"
```

Many farms only run once somebody switches them on. `--switch 5,10,18` lets the bot of each copy use the lever or button there, counted from the lowest corner of the farm. Both options can be given more than once:

```bash
target/release/puffkin-perf run --server target/profiling/puffkin --workload farm --bots 2 \
  --schematic cobble-farm.litematic --switch 5,10,18
```

`--command` runs a console command before the bots join, for example `--command "gamerule puffkin:redstone_tick_rate 40"`.

To find out whether a change helped, build both versions with the same profile and compare them:

```sh
cargo run --release -p puffkin-perf -- compare \
  --base ../before/target/profiling/puffkin \
  --candidate target/profiling/puffkin --workload mobs
```

This alternates the builds, six runs each by default, and takes about eight minutes. Keep the machine idle. Both builds must include `/profiler`.

The command exits with an error and lists the reasons when a result is not valid: a bot lost its connection, sent too few movements, was moved back or missed chunks, the scene was incomplete, the server logged an error, or one build finished less work than the other. `inconclusive` means the 99% confidence interval includes no change. Use more or longer runs before drawing a conclusion.

## Reading a report

- **TPS** counts finished ticks. It is not derived from the tick time.
- **CPU time** is what a thread used. **Waiting** is time a tick thread spent blocked, for example on a lock or on other threads.
- **Wall time** of a phase is how long the tick took for it. Parallel phases can use more CPU time than wall time.
- **Own** time was spent in the function itself, **total** also includes what it called. The same goes for allocated memory.
- Entity, block entity and scheduled block times include everything that ran during their tick, also work the thread picked up while it waited.
- The profiler samples each busy thread every 4 ms. Functions with only a few samples are guesses.
- Recording has a cost: ticks took about 7% longer in the `redstone` workload. `compare` therefore measures without samples.
- The CPU time of a thread comes from the operating system and is exact. The sampled time next to it is lower when threads run for a few microseconds at a time, like idle workers that wake up, find no work and go back to sleep.

Sampling works on Windows and Linux with x86-64 and on Linux with arm64. Other systems have all commands except the sampled recordings.

Windows keeps function names in a separate file. For a downloaded release, put the matching `.pdb` next to the server and name it `puffkin.pdb`. The report says when names are missing. Loading this file for the first report takes a few seconds and keeps up to about 1 GiB of RAM in use until the server restarts.
