# Blazekin hosting benchmarks

[Hosting scenarios and memory limits](2026-12-22-hosting.md) · [Release and hosting checklist](../RELEASE_CHECKLIST.md)

[Results from 22 December 2026](2026-12-22.md) cover startup, active RSS, CPU time, tick rate and RSS after disconnects. These synthetic tests use disposable worlds with no third-party plugins. They cannot establish production capacity or Java plugin compatibility.

## Run locally

Use Linux, Python 3.11+, JDK 25, taskset and the BlazeFolia verification modules from commit `dce12849a2a26c4bbd140e5d8ccd860e290b650c`. Both Rust servers use protocol 779. BlazeFolia uses 777. The harness imports the SHA-256 checked bot library through BlazeFolia and adapts the 779 login compression boundary and play packet IDs in each client worker.

1. Build Pumpkin at `c0763a5a3c7e804148ee133fef6ce48b6b2dc11c` and Blazekin in separate checkouts. For comparability with this report, use the same release settings for both.
2. Build BlazeFolia using its CI build script and locate its matching vanilla 26.3 server JAR. Put the JDK on PATH.
3. Set the paths in the example below. Pass `--accept-eula` only if you accept the Minecraft EULA. The harness uses offline authentication on loopback. Keep the ports private during the test.

```sh
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo build --release --locked -p pumpkin

export PYTHONPATH="$BLAZEFOLIA/rust/verification"
export MALLOC_ARENA_MAX=4
python3 benchmarks/hosting.py \
  --blazekin "$BLAZEKIN/target/release/blazekin" \
  --pumpkin "$PUMPKIN/target/release/pumpkin" \
  --blazefolia "$BLAZEFOLIA_JAR" --mojang "$VANILLA_26_3_JAR" \
  --server-cpus 0-17 --bot-cpus 18-29 --parallel --extended \
  --port 26933 --accept-eula > hosting.jsonl
```

Without `--parallel` the engines run sequentially on the same assigned CPUs. Use `--engines blazefolia blazekin pumpkin` to change the order, or specify a subset and provide only the corresponding paths. In parallel mode each CPU list is divided equally between the selected engines. Ports start at the supplied port and increase by one. Omit `--extended` for the five-player check. Each completed workload writes a JSON line. Temporary worlds are removed at the end of the run.

## Reading the numbers

- Each server gets seed 42, view distance 8, simulation distance 5 and synthetic clients sending small circular movement and tick-end packets. The client reads chunks and acknowledges batches. It does not render them or exercise combat, farms or plugins.
- The driver verifies BlazeFolia’s scheduler at startup. Five-player runs request two tick threads. Extended cases request six, including when reusing the small-server template. The original measurements used the two threads inherited from that template.
- Fresh RSS is measured five seconds after the server's readiness log. Each implementation defines readiness differently. This excludes pre-start downloads and does not guarantee that the spawn area has finished generating. First join measures the fastest client's login to initial position synchronization.
- The five-player case uses fresh spawn. Extended trials copy each engine's saved five-player world independently, then assign 200 players to a compact grid or 24 to a grid with 1,024 blocks between neighbors. The isolated grid uses Y=300 to keep the floating clients clear of seed 42 terrain. This reduces ground-level mob activity. Every snapshot checks connections and assigned horizontal positions. The driver verifies the view and simulation distances from login and subsequent updates. It tracks chunk arrivals and unloads from the first play packet. At radius 8 all 329 expected coordinates must be present for each client with no extras at both ends of the active window. For 24 isolated clients that covers 7,896 distinct chunks. A duplicate cannot conceal a missing coordinate.
- `full_view_s` and `full_view_cpu_s` cover the join wave through the first complete view on every client, including polling at half-second intervals. The active window waits at least five seconds beyond that and retains the previous minimum warmup. Earlier reports used only a fixed warmup. The `chunks` fields still count packets after spawn, which may exclude terrain received before the first position sync.
- `entity_updates_per_s` counts incoming entity position, rotation and position sync packets across all clients. It includes mobs and omits head-only changes. Every client must stay alive and connected and send movement during measurement.
- CPU is process CPU seconds divided by elapsed wall seconds. RSS uses MiB. Active memory is the median of periodic RSS samples after warmup. Peak uses process high-water RSS through the end of the active window. The empty series samples every five seconds after disconnect. Allocator behavior and file-backed pages affect RSS.
- Compare both tick rate and client movement rate before interpreting memory or CPU. BlazeFolia reports per-region metrics and the Rust engines report server metrics. A server delivering fewer chunks or ticks may also consume less CPU.

## Several idle servers on one host

Run one family at a time with no other processes using the same server image. Use the same environment and CPU set for each run.

```sh
python3 benchmarks/idle.py blazekin "$BLAZEKIN/target/release/blazekin"
python3 benchmarks/idle.py pumpkin "$PUMPKIN/target/release/pumpkin"
python3 benchmarks/idle.py blazefolia "$BLAZEFOLIA_JAR" --mojang "$VANILLA_26_3_JAR" --accept-eula
```

By default four processes share CPUs 0–7. They start sequentially in separate directories. Ten seconds after the last ready signal the harness starts a ten-second CPU sample, then reads each process's `smaps_rollup`. Each memory row gives RSS, proportional set size (PSS) and private resident pages in MiB. PSS apportions shared pages between processes. It excludes other host costs such as the control plane, filesystem cache outside these mappings and kernel allocations.

## Time to first server-list reply

```sh
taskset -c 0-1 python3 benchmarks/startup.py "$PUMPKIN/target/release/pumpkin" "$BLAZEKIN/target/release/blazekin"
```

This launches each Rust server ten times, alternating order and using new directories. It checks a Java status request over loopback after the ready log. The timer includes writing the minimal TOML file, process startup and the request. Files in the OS cache stay warm between trials. A status response does not imply a player can already move through a fully generated world.

## Hosting scenarios

Use the same environment and pinned client modules as above. Run one engine at a time for a controlled comparison. Use the same CPU allocation on each pass. The example runs the default 30-second samples. Use `--seconds 12` to reproduce the shorter smoke test and `--scenario towns`, `--scenario explore` or `--scenario fleet` to select one workload.

```sh
python3 benchmarks/scenarios.py blazekin "$BLAZEKIN/target/release/blazekin" --accept-eula
python3 benchmarks/scenarios.py pumpkin "$PUMPKIN/target/release/pumpkin" --accept-eula
python3 benchmarks/scenarios.py blazefolia "$BLAZEFOLIA_JAR" --mojang "$VANILLA_26_3_JAR" --accept-eula
```

By default the servers share CPUs 0–5, bots use CPUs 6–11 and a fleet uses four consecutive loopback ports starting at 26930. Override these with `--server-cpus`, `--bot-cpus` and `--port`. The output is one JSON object per successful scenario. All worlds are temporary. Tests check the full client view, input progress, reported ticks, process memory and CPU time.

- **Towns** starts eight groups of 25, each 1,024 blocks from its nearest neighbor. The first eight clients load terrain. The server builds a 13×13 stone platform in each town. The other 192 clients verify the center surface in their heightmap. Forty players reconnect. After a clean server restart the original eight clients check the saved positions and platform heights again.
- **Explore** starts 24 clients on a 1,024-block grid at Y=300. They move east by 0.225 blocks per movement frame. The test counts distinct chunk coordinates per client outside its initial view, includes catch-up time in the delivery rate and requires every final view to be complete. Half leave, the rest leave, then all reconnect to their saved positions after restart.
- **Fleet** starts independent servers with seeds 42–45 for an empty tenant, five spawn clients, four travelers and a 24-client spawn event. The event empties and fills again while the other servers continue. Memory and CPU lists follow that order. Tick and traffic lists cover only the three occupied servers. The combined PSS sample apportions shared pages between processes.

Synthetic clients cannot establish real player capacity, survival parity or plugin compatibility. Compare different engines only after reviewing player activity, world coverage, catch-up time and reported tick rates. Raw process measurements exclude the load driver and the hosting control plane.
