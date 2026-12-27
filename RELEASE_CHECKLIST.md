# Puffkin release and hosting checklist

**Checkpoint · 22 December 2026 · Experimental**

Keep this build on disposable worlds or internal copies with a known restore path. Use BlazeFolia for customers who depend on Bukkit, Paper or Folia plugins. Puffkin [runs Bukkit plugins](README.md#bukkit-plugins) with an incomplete API, so test each plugin first. It is the candidate for lightweight SMPs and events using its supported native and Wasm APIs.

[Hosting measurements](benchmarks/2026-12-22-hosting.md) · [Recorded samples](benchmarks/2026-12-22-hosting.json) · [Reproduction guide](benchmarks/README.md)

## Where we stand

| Goal | Best current evidence | Decision |
|---|---|---|
| 24 independent views under 1 GB | 785 MiB with local movement, 949 MiB peak in a 12-second trip, 1,090 MiB peak in a 45-second trip. Since [#53](https://github.com/ModLabsCC/puffkin/pull/53) up to 1,222 MiB peak in a 20-second trip | Keep the goal open. Do not assign a hard 1 GB memory limit. |
| CPU close to BlazeFolia | 0.73 vs 0.75 cores in eight towns. Since [#53](https://github.com/ModLabsCC/puffkin/pull/53) 1.60 to 1.62 vs 1.65 to 1.76 during travel, but 0.84 to 0.92 vs 0.60 to 0.66 while 24 separate players stand | Generation is on par. Look at natural mob spawning next. |
| 200 players | Eight towns held 20 TPS, 40 clients rejoined, eight platform heights survived restart | Promising for events. Distributed survival capacity remains unknown. |
| Low-cost hosting | Four processes with 33 players used 601 MiB combined PSS and 0.84 cores in the short mixed trial | Measure a real hosting node including proxy, storage and control plane before setting quotas. |
| Fast restart | 24 saved positions received complete views 2.50 seconds after the login wave began | Track launch, first login and complete views separately. |
| Low idle cost | Four tenants used 178 MiB PSS initially and 328 MiB after the session | Test repeated sessions and suspend long-idle tenants. |

The figures above describe local prototypes. The final scheduling thresholds and active heap trim still need a combined release-build run. See the [limitations](benchmarks/2026-12-22-hosting.md#what-was-measured) before comparing figures.

## Implemented

- [x] Skip Bedrock key discovery on Java-only starts and make upstream services opt-in for new configurations.
- [x] Bound generation workers, retire density scratch buffers and release the empty scheduler graph.
- [x] Read saved chunks before expanding generation dependencies. Retire temporary neighbors once their consumers finish, keeping the complete playable view and explicit partial tickets.
- [x] Prioritize finishing nearby generation work under large simultaneous loads to limit dense intermediate chunks.
- [x] Request a glibc heap trim off the tick thread after substantial unloads settle. Keep the existing empty-server passes. This is Linux-specific and cannot release live allocations.
- [x] Check outbound packet listeners once per tracking broadcast. Pack small current-version updates while flushing is suspended, preserve packet boundaries and drain before ordered sends.
- [x] Verify actual client chunk coordinates, advertised distances, health, movement and reconnects. Confirm BlazeFolia's configured thread count on copied worlds.
- [x] Add 200-player towns, 24 independent explorers, a four-tenant host, restart checks and comparisons with both reference engines.

## Checks at this checkpoint

The code at [`138c0eb92`](https://github.com/ModLabsCC/puffkin/commit/138c0eb92c639a6b95e38dea21f2043a2eef2cc6) passed 2,120 release-mode library tests across core (1,449), protocol (225) and world (446). The TNT chain benchmark was ignored by design. The packet test compared individual frames with packed updates at three compression thresholds and checked that queued byte reservations returned to zero.

Formatting and Clippy passed for the affected code. Cargo flagged a future Rust incompatibility in `proc-macro-error2` 2.0.1. Two standalone trim tests passed. The dedicated server still needs an end-to-end check of memory recovery under load.

## Release blockers

### P0 · World safety and compatibility

- [ ] Build a signed candidate from a clean commit. Record its hash, toolchain, protocol versions and enabled features. Run the tests and benchmarks against that exact artifact.
- [ ] Repeat exploration, teleportation, border crossing, dimension change and reconnect during saves. Check for stalled tickets, starvation, missing lighting, duplicate entities and unintended regeneration.
- [ ] Compare block states, inventories, block entities, pending fluid and block ticks, structure metadata, player data and plugin-owned data before and after unload and restart. Include negative coordinates and custom dimensions.
- [ ] Interrupt a disposable server during generation and save. Test a full disk and write errors. Restore a backup and document recovery and rollback before opening persistent worlds.
- [ ] Test real Java clients in survival near the ground, with authentication, encryption, compression, slow connections, packet loss and disconnects mid-batch. Verify no packet reordering, missed observations, leaked pending bytes or stale player tracking.
- [ ] Exercise native and Wasm plugins that observe, cancel and transform outgoing packets, rewrite legacy versions, change worlds and persist data. Publish a tested version and plugin compatibility matrix.
- [ ] Review dependency risks, third-party notices and distribution requirements. Keep private changes inside the private repository.
- [x] Add [versioned vanilla recording, replay and seeded tests](tools/parity/README.md) for circuits, hopper timing, displays and interaction history.
- [ ] Before release, replay both suites on the candidate and run fresh randomized comparisons. Expand coverage to cross-chunk tick order, restarts and client-visible display metadata.

### P0 · Performance and reliability

- [ ] Repeat three-way comparisons sequentially on the same host and CPU set, rotating order. Use at least three runs per workload. Record p50/p95/p99 tick time, CPU seconds, client movement, complete views, RSS, PSS and cgroup peak.
- [ ] Demonstrate the 24-player target through sustained travel, saves and rejoin at view 8 and simulation 5. Count each of the 7,896 visible chunks. Track the slowest client's first usable area and complete view as well as total throughput.
- [ ] Compare CPU per new client chunk and catch-up time against both baselines at equal movement speed. Profile noise generation, aquifers, partial chunk reloads, lighting and save amplification.
- [ ] Recheck the new active trim after 24 → 12 → 0 players. Measure memory at 3, 10, 30 and 120 seconds, and record any tick spikes while memory returns. Repeat after enough cycles to reveal retained arenas or caches.
- [ ] Test 200 players clustered, split among towns, and dispersed. Ramp distributed runs through 50, 100 and 150 with a host memory guard. Verify input and chunk delivery before accepting any CPU improvement.
- [ ] Run an endurance test with joins, logouts, exploration, active farms, redstone, combat, autosaves and backups. Require stable memory after warm-up, no lost clients or corrupt saves and no unexplained TPS collapse.
- [ ] Verify first boot and shutdown on the intended Linux host. Compare cold disk, warm cache, process-ready time, status response and time until a client can play.

## Hosting roadmap

### Before a private pilot

- [ ] **Choose the engine at creation.** Offer a validated Puffkin SMP preset and a separate BlazeFolia preset for Java plugins. Explain world-format and plugin restrictions before creation. Require a tested conversion and backup before switching engines.
- [ ] **Isolate every tenant.** Give each a separate identity, writable world directory, ports, resource and disk limits. Restrict filesystem and network access. Keep untrusted native plugins off shared hosts.
- [ ] **Budget for bursts.** Measure cgroup memory, page cache, CPU throttling, save queues and disk latency. Reserve capacity for simultaneous starts and exploration. Use fleet PSS to estimate sharing and cgroup peaks to set individual limits.
- [ ] **Protect busy neighbors.** Limit concurrent world generation, uploads and restores per node. Queue bursts fairly. Test one noisy tenant alongside latency-sensitive servers and measure the other tenants' p99 tick times.
- [ ] **Sleep empty worlds.** Save and confirm shutdown after an idle grace period. Let a lightweight proxy answer status, coalesce simultaneous joins into one wake-up and show progress until the backend is ready. Test failed wakes and stale locks.
- [ ] **Make recovery routine.** Store per-world backups separately, test restores, retain previous binaries and configs, and expose save health and last successful backup to operators.
- [ ] **Observe each instance.** Export tick percentiles, CPU, RSS, unloaded chunks, generation and I/O backlog, login latency, active users, disk usage and abnormal exits. Alert on repeated crashes or memory that fails to settle.

### Before a wider rollout

- [ ] Run a node saturation trial with idle, small survival, exploration and event tenants in realistic proportions. Include simultaneous wakes, scheduled backups, proxy overhead and a node draining for maintenance.
- [ ] Calculate cost per active player-hour, sleeping world and stored GiB from measured usage. Publish limits by workload and leave recovery headroom. Avoid deriving a per-player price from a single crowded spawn.
- [ ] Roll out by cohort, starting with copied internal worlds. Keep automatic rollback for binary regressions separate from restoring world data. Document the stop and restore procedure for support.
- [ ] Explore bounded reuse of encoded chunk data for shared views, with invalidation on mutation and separate handling for plugin transforms. Measure hit rate and retained bytes first. Keep terrain palette changes deferred.

## Reference ideas

[Horizon](https://github.com/horizon-rust/horizon/blob/HEAD/docs/performance/server-benchmarks.md) helped shape the travel metric. [Soulshale](https://github.com/hthoene/soulshale/blob/HEAD/crates/soulshale-chunk/src/light.rs) and [Calcite](https://github.com/tinuxongit/calcite/blob/HEAD/crates/lighting/src/data_layer.rs) are useful references for uniform light storage. Puffkin already handles uniform light, so profile mixed sections before changing them. [Valence](https://github.com/valence-rs/valence/blob/HEAD/crates/valence_server/src/layer/chunk/loaded.rs) illustrates cached chunk initialization packets. The [Rust server directory](https://dayssincelastrustmcserver.com/) links other implementations to investigate.
