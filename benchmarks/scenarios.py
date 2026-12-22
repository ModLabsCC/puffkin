#!/usr/bin/env python3
"""Exercise disposable loopback servers with moving clients, player churn and restarts."""

import argparse
import asyncio
import json
import math
import os
import shutil
import statistics
import sys
import tempfile
import time
from contextlib import AsyncExitStack, asynccontextmanager
from pathlib import Path

import hosting
from hosting import clients, complete_views, isolation, load
from idle import mem

TOWN_Y = 160
TOWN_SIZE = 25
TOWN_COUNT = 8


def town_center(index):
    group = index // TOWN_SIZE
    return (group % 4 * 64, group // 4 * 64)


def town_position(index):
    x, z = town_center(index)
    local = index % TOWN_SIZE
    return (
        x * 16 + 4.5 + 2 * (local % 5),
        float(TOWN_Y),
        z * 16 + 4.5 + 2 * (local // 5),
    )


def remote_position(index):
    return 1024 * (index % 6) + 8.5, 300.0, 1024 * (index // 6) + 8.5


class HeightView(hosting.ObservedView):
    """Use the driver's full heightmap decoder only for the town's center chunk."""

    def __init__(self, index, radius, module):
        super().__init__(index, radius, module)
        self.center = town_center(index)
        self.surface = None


# Worker processes import this module too. The stock stress driver instantiates
# the per-worker view via hosting.factory when it connects the first client.
hosting.ObservedView = HeightView


def percentile(numbers, p):
    return sorted(numbers)[math.ceil(p * len(numbers)) - 1]


def verify_positions(snapshot, positions):
    if set(snapshot) != set(positions):
        raise RuntimeError("unexpected set of connected clients")
    for i, bot in snapshot.items():
        x, _, z = positions[i]
        if not bot.connected or abs(bot.x - x) > 1 or abs(bot.z - z) > 1:
            raise RuntimeError(
                f"client {i} expected ({x}, {z}), got ({bot.x}, {bot.z})"
            )


def footprint(bot):
    x, z = math.floor(bot.x / 16), math.floor(bot.z / 16)
    return {(x + dx, z + dz) for dx, dz in isolation.offsets(8)}


def memory(servers):
    values = [mem(server.proc) for server in servers]
    return dict(
        rss_mib=[v[0] for v in values],
        pss_mib=sum(v[1] for v in values),
        private_mib=sum(v[2] for v in values),
    )


def cpu(servers):
    return [load.process_sample(r.proc.pid)[1] for r in servers]


async def ticks(r):
    if hasattr(r, "tick_report"):
        report = await r.tick_report()
        return report["lowest_tps"], report["highest_reported_region_mspt"]
    return await hosting.tick(r)


def snapshot_delta(before, after, elapsed):
    if set(before) != set(after) or not all(
        b.connected and b.movement_frames > before[i].movement_frames
        for i, b in after.items()
    ):
        raise RuntimeError("lost client or stalled input")
    rates = [
        (b.movement_frames - before[i].movement_frames) / elapsed
        for i, b in after.items()
    ]
    return dict(
        movement_hz=statistics.mean(rates),
        slowest_hz=min(rates),
        corrections=sum(
            b.corrections - before[i].corrections for i, b in after.items()
        ),
    )


async def sample(servers, pools, seconds):
    active = [(i, p) for i, p in enumerate(pools) if p]
    before = [await p.snapshot() for _, p in active]
    start_cpu = cpu(servers)
    start = time.monotonic()
    readings = []
    while time.monotonic() - start < seconds:
        tick_data = await asyncio.gather(*(ticks(servers[i]) for i, _ in active))
        readings.append((memory(servers), tick_data))
        await asyncio.sleep(min(3, max(0, seconds - (time.monotonic() - start))))
    elapsed = time.monotonic() - start
    cores = [
        (end - begin) / elapsed
        for begin, end in zip(start_cpu, cpu(servers), strict=True)
    ]
    after = [await p.snapshot() for _, p in active]
    return dict(
        seconds=elapsed,
        cores=cores,
        total_cores=sum(cores),
        median_rss_mib=[
            statistics.median(m["rss_mib"][i] for m, _ in readings)
            for i in range(len(servers))
        ],
        peak_rss_mib=[load.peak_rss(r.proc.pid) for r in servers],
        median_pss_mib=statistics.median(m["pss_mib"] for m, _ in readings),
        min_tps=[min(t[i][0] for _, t in readings) for i in range(len(active))],
        max_reported_mspt=[
            max(t[i][1] for _, t in readings) for i in range(len(active))
        ],
        traffic=[
            snapshot_delta(a, b, elapsed) for a, b in zip(before, after, strict=True)
        ],
    )


async def join(pool, indices, count):
    start = time.monotonic()
    times = await pool.join(indices)
    joined = time.monotonic() - start
    await complete_views(pool, count)
    return dict(
        count=len(times),
        join_s=joined,
        login_p50_ms=statistics.median(times),
        login_p95_ms=percentile(times, 0.95),
        full_view_s=time.monotonic() - start,
    )


def client_pool(opts, root, port, workers):
    return clients.ClientPool(
        root if opts.engine == "blazefolia" else root / "v779",
        port,
        set(load.cpu_list(opts.bot_cpus)),
        workers,
        view_distance=8,
    )


@asynccontextmanager
async def host(opts, folder, count, slot=0, restart=False):
    cfg = argparse.Namespace(**vars(opts))
    cfg.port += slot
    server = hosting.configure_server(
        cfg,
        folder,
        opts.engine,
        opts.binary,
        count,
        world_seed=42 + slot,
        restart=restart,
    )
    async with server as r:
        hosting.check_threads(r)
        yield r
    bad = [
        line
        for line in r.lines
        if "ERROR" in line or "panicked" in line or "suffocated in a wall" in line
    ]
    if bad or r.proc.returncode:
        raise RuntimeError((folder.name, r.proc.returncode, bad[:4]))


async def prepare(opts, root, folder, positions, slot=0):
    """Get a real player save from this engine and seed, then place the test accounts."""
    async with host(opts, folder, len(positions), slot):
        async with client_pool(opts, root, opts.port + slot, 1) as pool:
            await join(pool, [0], 1)
            await pool.drop([0])
            await asyncio.sleep(2)
    hosting.place_players(root, folder, positions)


async def explore(servers, pools, explorers, seconds):
    before = await explorers.snapshot()
    await explorers.start_chunk_trace()
    await explorers.travel(before, 0.225)
    start = time.monotonic()
    data = await sample(servers, pools, seconds)
    await explorers.travel(before, None)
    moving = time.monotonic() - start
    await complete_views(explorers, len(before))
    elapsed = time.monotonic() - start
    traced = await explorers.stop_chunk_trace()
    after = await explorers.snapshot()
    new_counts = []
    distances = []
    for i, b in after.items():
        distance = b.x - before[i].x
        if distance < seconds * 3 or abs(b.z - before[i].z) > 1:
            raise RuntimeError(
                f"client {i} failed to travel east ({distance:.1f} blocks)"
            )
        original = footprint(before[i])
        delivered = set(traced[i]) - original
        required = footprint(b) - original
        if not required or not required <= delivered:
            raise RuntimeError(f"client {i} missed newly visible chunks")
        distances.append(distance)
        new_counts.append(len(delivered))
    data.update(
        moving_s=moving,
        catch_up_s=elapsed - moving,
        min_distance=min(distances),
        max_distance=max(distances),
        new_client_chunks=sum(new_counts),
        new_client_chunks_per_s=sum(new_counts) / elapsed,
    )
    return data, {i: (b.x, 0, b.z) for i, b in after.items()}


async def explorer_run(opts, root):
    folder = root / "explore"
    positions = [remote_position(i) for i in range(24)]
    await prepare(opts, root, folder, positions)
    data = {}
    async with host(opts, folder, 24, restart=True) as server:
        async with client_pool(opts, root, opts.port, 6) as pool:
            data["arrival"] = await join(pool, range(24), 24)
            verify_positions(await pool.snapshot(), dict(enumerate(positions)))
            await asyncio.sleep(5)
            data["active"] = await sample([server], [pool], opts.seconds)
            await complete_views(pool, 24, 0)
            data["travel"], saved = await explore([server], [pool], pool, opts.seconds)
            data["after_travel"] = memory([server])
            await pool.drop(range(1, 24, 2))
            await asyncio.sleep(10)
            await complete_views(pool, 12)
            data["half_empty"] = memory([server])
        await asyncio.sleep(20)
        data["empty"] = memory([server])
    async with host(opts, folder, 24, restart=True) as server:
        async with client_pool(opts, root, opts.port, 6) as pool:
            data["restart"] = await join(pool, range(24), 24)
            verify_positions(await pool.snapshot(), saved)
            await asyncio.sleep(5)
            data["restored"] = memory([server])
            data["restored_peak_mib"] = load.peak_rss(server.proc.pid)
    return data


async def towns(opts, root):
    count = TOWN_COUNT * TOWN_SIZE
    folder = root / "towns"
    positions = [town_position(i) for i in range(count)]
    await prepare(opts, root, folder, positions)
    leaders = list(range(0, count, TOWN_SIZE))
    others = sorted(set(range(count)) - set(leaders))
    data = {}
    async with host(opts, folder, count, restart=True) as server:
        async with client_pool(opts, root, opts.port, 6) as pool:
            data["leaders"] = await join(pool, leaders, len(leaders))
            heights = await pool.surfaces()
            if any(y is None or y >= TOWN_Y for y in heights.values()):
                raise RuntimeError(f"unsafe platform height for terrain {heights}")
            command = server.command if hasattr(server, "command") else server.cmd
            for i in leaders:
                x, z = town_center(i)
                await command(
                    f"fill {x * 16 + 2} {TOWN_Y - 1} {z * 16 + 2} {x * 16 + 14} {TOWN_Y - 1} {z * 16 + 14} minecraft:stone"
                )
            await asyncio.sleep(3)
            data["arrivals"] = await join(pool, others, count)
            verify_positions(await pool.snapshot(), dict(enumerate(positions)))
            heights = await pool.surfaces()
            if any(heights[i] != TOWN_Y for i in others):
                raise RuntimeError(
                    f"platforms missing for incoming clients {set(heights[i] for i in others)}"
                )
            await asyncio.sleep(5)
            data["active"] = await sample([server], [pool], opts.seconds)
            await complete_views(pool, count, 0)
            wave = range(4, count, 5)
            await pool.drop(wave)
            await asyncio.sleep(5)
            await complete_views(pool, count - len(wave))
            data["return_wave"] = await join(pool, wave, count)
            verify_positions(await pool.snapshot(), dict(enumerate(positions)))
            data["rejoined"] = await sample([server], [pool], opts.seconds)
            await complete_views(pool, count, 0)
        await asyncio.sleep(20)
        data["empty"] = memory([server])
    async with host(opts, folder, count, restart=True) as server:
        async with client_pool(opts, root, opts.port, 2) as pool:
            data["restart"] = await join(pool, leaders, len(leaders))
            verify_positions(await pool.snapshot(), {i: positions[i] for i in leaders})
            restored = await pool.surfaces()
            if set(restored.values()) != {TOWN_Y}:
                raise RuntimeError(f"missing platforms after restart: {restored}")
            data["saved_platforms"] = len(restored)
    return data


async def fleet(opts, root):
    """Four independent tenants share the entire server CPU set."""
    counts = [0, 5, 4, 24]
    folders = [root / f"tenant-{i}" for i in range(len(counts))]
    positions = [remote_position(i) for i in range(counts[2])]
    await prepare(opts, root, folders[2], positions, 2)
    async with AsyncExitStack() as hosts:
        servers = [
            await hosts.enter_async_context(
                host(opts, folders[i], count, i, restart=(i == 2))
            )
            for i, count in enumerate(counts)
        ]
        data = dict(
            players=counts,
            seeds=[42 + i for i in range(len(counts))],
            ready_s=[
                s.ready_seconds if hasattr(s, "ready_seconds") else s.ready
                for s in servers
            ],
        )
        await asyncio.sleep(5)
        data["idle"] = memory(servers)
        async with AsyncExitStack() as sessions:
            pools = [None] + [
                await sessions.enter_async_context(
                    client_pool(opts, root, opts.port + i, 1 if count <= 5 else 3)
                )
                for i, count in enumerate(counts)
                if i
            ]
            data["arrivals"] = await asyncio.gather(
                *(join(p, range(n), n) for p, n in zip(pools, counts, strict=True) if p)
            )
            verify_positions(await pools[2].snapshot(), dict(enumerate(positions)))
            await asyncio.sleep(5)
            data["mixed"], _ = await explore(servers, pools, pools[2], opts.seconds)
            for i in (1, 3):
                await complete_views(pools[i], counts[i], 0)
            await pools[3].drop(range(counts[3]))
            await asyncio.sleep(15)
            data["lobby_empty"] = memory(servers)
            data["second_wave"] = await join(pools[3], range(counts[3]), counts[3])
            data["rejoined"] = await sample(servers, pools, opts.seconds)
            for i in (1, 2, 3):
                await complete_views(pools[i], counts[i], 0)
        await asyncio.sleep(20)
        data["empty"] = memory(servers)
    return data


async def main():
    scenarios = {"towns": towns, "explore": explorer_run, "fleet": fleet}
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("engine", choices=("pumpkin", "blazekin", "blazefolia"))
    p.add_argument("binary", type=lambda s: Path(s).resolve(strict=True))
    p.add_argument("--scenario", nargs="+", choices=scenarios, default=list(scenarios))
    p.add_argument("--mojang", type=lambda s: Path(s).resolve(strict=True))
    p.add_argument("--java", default="java")
    p.add_argument("--server-cpus", default="0-5")
    p.add_argument("--bot-cpus", default="6-11")
    p.add_argument("--port", default=26930, type=int)
    p.add_argument("--seconds", default=30, type=int)
    p.add_argument("--accept-eula", action="store_true", required=True)
    opts = p.parse_args()
    if opts.engine == "blazefolia" and not opts.mojang:
        p.error("BlazeFolia needs --mojang")
    servers = set(load.cpu_list(opts.server_cpus))
    bots = set(load.cpu_list(opts.bot_cpus))
    if (
        not servers
        or not bots
        or servers & bots
        or not (servers | bots) <= os.sched_getaffinity(0)
    ):
        p.error("supply disjoint nonempty CPU lists available on this host")
    if (
        opts.seconds < 10
        or not 1 <= opts.port <= 65532
        or len(set(opts.scenario)) != len(opts.scenario)
    ):
        p.error("use distinct scenarios, at least ten seconds and four usable ports")
    original = Path.cwd()
    for name in opts.scenario:
        with tempfile.TemporaryDirectory(prefix=f"blazekin-{name}-") as tmp:
            root = Path(tmp).resolve()
            try:
                os.chdir(root)
                load.import_bots(root)
                (root / "v779").mkdir()
                shutil.copy(root / "bot_protocol.py", root / "v779")
                data = await scenarios[name](opts, root)
                disk = (
                    sum(
                        f.stat().st_size
                        for f in root.glob("*/world/**/*")
                        if f.is_file()
                    )
                    / 2**20
                )
                print(
                    json.dumps(
                        dict(
                            engine=opts.engine,
                            scenario=name,
                            server_cpus=opts.server_cpus,
                            bot_cpus=opts.bot_cpus,
                            world_mib=disk,
                            verified_chunks_per_client=len(isolation.offsets(8)),
                            **data,
                        )
                    ),
                    flush=True,
                )
            except Exception:
                for log in root.glob("*/console.log"):
                    lines = log.read_text(errors="replace").splitlines()
                    problems = [
                        line
                        for line in lines
                        if any(
                            keyword in line.lower()
                            for keyword in (
                                "warn",
                                "error",
                                "exception",
                                "disconnect",
                                "lost connection",
                                "panicked",
                                "blocked",
                                "failed",
                                "unknown command",
                            )
                        )
                    ]
                    print(
                        log.parent.name,
                        *problems[:12],
                        *lines[-4:],
                        sep="\n",
                        file=sys.stderr,
                    )
                raise
            finally:
                os.chdir(original)


if __name__ == "__main__":
    asyncio.run(main())
