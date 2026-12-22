#!/usr/bin/env python3
"""Linux localhost benchmark. Use BlazeFolia dce1284 verification modules on PYTHONPATH."""

import argparse
import asyncio
import json
import os
import re
import shutil
import signal
import statistics
import tempfile
import time
from contextlib import asynccontextmanager
from pathlib import Path
from types import SimpleNamespace

import clients
import load

# Each spawned client worker handles exactly one protocol. Keep the upstream
# client source hash checked by BlazeFolia, and adapt only at the packet boundary.
orig_type = clients.client_type


def versioned(path):
    m = load.import_bots(path)
    if path.name == "v779":
        m.PROTOCOL_26_3 = 779
    return m


clients.import_bots = versioned


def factory(module, view_distance=None):
    base = orig_type(module, view_distance)
    if module.PROTOCOL_26_3 == 777:
        return base
    clients.PLAY_PAYLOAD_PACKETS = {0x21, 0x2E, 0x3F, 0x4A}
    clients.CHUNK_BATCH_FINISHED = 12
    clients.CHUNK_WITH_LIGHT = 47

    class Bot(base):
        playing = False
        pending = None
        login = True

        async def send_packet(self, packet, payload=b""):
            await super().send_packet(packet, payload)
            # 26.4 applies compression only after the uncompressed login ACK.
            if self.login and packet == 3:
                self.login = False
                if self.pending is not None:
                    self.compression_threshold = self.pending

        async def _play_reader(self):
            self.playing = True
            return await super()._play_reader()

        async def read_packet(self):
            pid, data = await super().read_packet()
            while self.login and pid == 3:
                self.pending = module.unpack_varint_from_bytes(data)[0]
                pid, data = await super().read_packet()
            if self.playing:
                # Correct the parent reader's protocol 777 position counter.
                if pid == 74 and self.spawned.is_set():
                    self.corrections += 1
                if pid == 73 and self.spawned.is_set():
                    self.corrections -= 1
                return {0x21: 0x20, 0x2E: 0x2D, 0x3F: 0x3E, 0x4A: 0x49, 0x0C: 0x0B}.get(
                    pid, -1
                ), data
            return pid, data

    return Bot


clients.client_type = factory

CONFIG = """seed = "42"
allow_flight = true
spawn_protection = 0
[networking.java]
address = "127.0.0.1:{port}"
online_mode = false
encryption = false
view_distance=8
simulation_distance=5
[networking.java.authentication]
enabled=false
[networking.bedrock]
enabled = false
[networking.bedrock.nethernet]
enabled = false
[telemetry]
enabled = false
[update_checker]
enabled = false
[commands]
use_tty=false
[logging]
color=false
"""


@asynccontextmanager
async def rust_server(folder, binary, port, cpus):
    (folder / "pumpkin.toml").write_text(CONFIG.format(port=port))
    start = time.monotonic()
    p = await asyncio.create_subprocess_exec(
        "taskset", "-c", cpus, str(binary), cwd=folder, stdin=-1, stdout=-1, stderr=-2
    )
    lines = []
    ready = asyncio.Event()

    async def reader():
        with (folder / "console.log").open("w") as f:
            async for b in p.stdout:
                line = re.sub(r"\x1b\[[0-9;]*m", "", b.decode(errors="replace")).strip()
                print(line, file=f, flush=True)
                lines.append(line)
                if "Server is now running" in line:
                    ready.set()
            if not ready.is_set():
                ready.set()

    task = asyncio.create_task(reader())

    async def cmd(s):
        p.stdin.write((s + "\n").encode())
        await p.stdin.drain()

    try:
        await asyncio.wait_for(ready.wait(), 30)
        if task.done():
            raise RuntimeError(lines[-5:])
        elapsed = time.monotonic() - start
        yield SimpleNamespace(
            proc=p, lines=lines, cmd=cmd, ready=elapsed, folder=folder, port=port
        )
    finally:
        if p.returncode is None:
            try:
                await cmd("stop")
                await asyncio.wait_for(p.wait(), 40)
            except (TimeoutError, BrokenPipeError, ConnectionError):
                if p.returncode is None:
                    p.send_signal(signal.SIGINT)
                try:
                    await asyncio.wait_for(p.wait(), 25)
                except TimeoutError:
                    p.kill()
                    await p.wait()
        await task
        if p.returncode:
            raise RuntimeError(p.returncode)


async def tick(r):
    off = len(r.lines)
    await r.cmd("tps")
    for _ in range(60):
        for line in r.lines[off:]:
            m = re.search(r"TPS:\s*([0-9.]+)\s*MSPT:\s*([0-9.]+)ms", line)
            if m:
                return list(map(float, m.groups()))
        await asyncio.sleep(0.05)
    raise RuntimeError("No TPS")


async def trial(opts, root, engine, binary, count, layout, seed=None):
    bf = engine == "blazefolia"
    slug = "base" if engine == "pumpkin" else engine
    folder = root / f"{slug}-{count}-{layout}"
    cfg = SimpleNamespace(
        view_distance=8,
        simulation_distance=5,
        tick_threads=2 if count == 5 else 6,
        java=opts.java,
        bots=count,
        port=opts.port,
        jfr=False,
        hosting=True,
        elastic=True,
        linux_trim=True,
        compact_idle=True,
        heap_start="128m",
        heap_max="4g",
        server_cpus=opts.server_cpus,
        mojang_jar=opts.mojang,
    )
    if bf:
        load.configure(folder, cfg, seed)
        ctx = load.Server(folder, binary, cfg)
    else:
        folder.mkdir()
        if seed:
            shutil.copytree(seed / "world", folder / "world")
        ctx = rust_server(folder, binary, opts.port, opts.server_cpus)
    if seed:
        positions = [
            (0.5 + 2 * (i % 15), 120.0, 0.5 + 2 * (i // 15))
            if layout == "cluster"
            else (0.5 + 1024 * (i % 6), 300.0, 0.5 + 1024 * (i // 6))
            for i in range(count)
        ]
        module = load.import_bots(root)
        module.REGIONS_8 = positions
        # The template library uses an obsolete UUID convention in directories
        # containing "pumpkin". 779 uses the same offline UUIDs as 777.
        module.prepare_playerdata_positions(folder.relative_to(root), count, True)
        if len(list((folder / "world/players/data").glob("*.dat"))) != count:
            raise RuntimeError("missing player data")

    def verify(snapshot):
        if len(snapshot) != count or not all(b.connected for b in snapshot.values()):
            raise RuntimeError("client disconnected")
        if seed and any(
            abs(b.x - positions[i][0]) > 1 or abs(b.z - positions[i][2]) > 1
            for i, b in snapshot.items()
        ):
            raise RuntimeError("position mismatch")

    async with ctx as r:
        data = dict(
            engine=engine,
            players=count,
            layout=layout,
            server_cpus=opts.server_cpus,
            bot_cpus=opts.bot_cpus,
            ready_s=r.ready_seconds if bf else r.ready,
            samples=[],
        )
        if not seed:
            await asyncio.sleep(5)
            data["fresh_mib"] = load.process_sample(r.proc.pid)[0]
        async with clients.ClientPool(
            root if bf else root / "v779",
            opts.port,
            set(load.cpu_list(opts.bot_cpus)),
            1 if count == 5 else 6,
        ) as pool:
            start = time.monotonic()
            times = await pool.join(range(count))
            data.update(join_sec=time.monotonic() - start, first_ms=min(times))
            data["warmup_s"] = (
                20 if count == 5 else (60 if layout == "isolated" else 25)
            )
            await asyncio.sleep(data["warmup_s"])
            before = await pool.snapshot()
            verify(before)
            data["chunks"] = [b.chunk_packets for b in before.values()]
            cpu = load.process_sample(r.proc.pid)[1]
            start = time.monotonic()
            for i in range(6 if count == 5 else 10):
                if bf:
                    info = await r.tick_report()
                    t, ms = info["lowest_tps"], info["highest_reported_region_mspt"]
                else:
                    t, ms = await tick(r)
                verify(await pool.snapshot())
                data["samples"].append(
                    dict(rss=load.process_sample(r.proc.pid)[0], tps=t, mspt=ms)
                )
                await asyncio.sleep(
                    3
                    if count == 5
                    else max(0, start + 3.33 * (i + 1) - time.monotonic())
                )
            sec = time.monotonic() - start
            after = await pool.snapshot()
            verify(after)
            data["chunks_end"] = [b.chunk_packets for b in after.values()]
            if min(data["chunks_end"]) == 0:
                raise RuntimeError("no chunks received by at least one client")
            data.update(
                cores=(load.process_sample(r.proc.pid)[1] - cpu) / sec,
                peak=load.peak_rss(r.proc.pid),
                movement_hz=sum(
                    b.movement_frames - before[j].movement_frames
                    for j, b in after.items()
                )
                / count
                / sec,
                corrections=sum(
                    b.corrections - before[j].corrections for j, b in after.items()
                ),
                median_rss=statistics.median(s["rss"] for s in data["samples"]),
                min_tps=min(s["tps"] for s in data["samples"]),
            )
        data["empty"] = []
        for _ in range(6):
            await asyncio.sleep(5)
            data["empty"].append(load.process_sample(r.proc.pid)[0])
    if r.proc.returncode or any(
        "ERROR" in line or "panicked" in line or "suffocated in a wall" in line
        for line in r.lines
    ):
        raise RuntimeError((engine, r.proc.returncode, r.lines[-10:]))
    print(json.dumps(data), flush=True)
    return folder


async def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ["blazekin", "pumpkin", "blazefolia", "mojang"]:
        p.add_argument(
            "--" + name,
            required=True,
            type=lambda path: Path(path).resolve(strict=True),
        )
    p.add_argument("--java", default="java")
    p.add_argument("--server-cpus", default="0-7")
    p.add_argument("--bot-cpus", default="8-13")
    p.add_argument("--port", default=26920, type=int)
    p.add_argument("--accept-eula", required=True, action="store_true")
    p.add_argument("--extended", action="store_true")
    p.add_argument(
        "--parallel",
        action="store_true",
        help="split the CPU lists equally between three servers, on three consecutive ports",
    )
    opts = p.parse_args()
    engines = ["pumpkin", "blazekin", "blazefolia"]
    lanes = len(engines) if opts.parallel else 1
    server = sorted(set(load.cpu_list(opts.server_cpus)))
    bots = sorted(set(load.cpu_list(opts.bot_cpus)))
    if set(server) & set(bots):
        p.error("use disjoint CPU sets")
    if not set(server + bots) <= os.sched_getaffinity(0):
        p.error("selected CPUs unavailable in this process")
    if not 1 <= opts.port <= 65536 - lanes:
        p.error("invalid port range")
    if any(not cpus or len(cpus) % lanes for cpus in [server, bots]):
        p.error(
            "supply non-empty CPU lists divisible by the number of simultaneous servers"
        )

    def lane(cpus, index):
        size = len(cpus) // lanes
        return ",".join(map(str, cpus[index * size : (index + 1) * size]))

    async def suite(root, index, engine):
        settings = argparse.Namespace(**vars(opts))
        settings.server_cpus = lane(server, index)
        settings.bot_cpus = lane(bots, index)
        settings.port += index
        binary = getattr(settings, engine)
        seed = await trial(settings, root, engine, binary, 5, "spawn")
        if opts.extended:
            await trial(settings, root, engine, binary, 200, "cluster", seed)
            await trial(settings, root, engine, binary, 24, "isolated", seed)

    original = Path.cwd()
    with tempfile.TemporaryDirectory(prefix="blazekin-load-") as tmp:
        root = Path(tmp).resolve()
        try:
            os.chdir(root)
            load.import_bots(root)
            (root / "v779").mkdir()
            shutil.copy(root / "bot_protocol.py", root / "v779")
            if opts.parallel:
                async with asyncio.TaskGroup() as group:
                    for index, engine in enumerate(engines):
                        group.create_task(suite(root, index, engine))
            else:
                for engine in engines:
                    await suite(root, 0, engine)
        finally:
            os.chdir(original)


if __name__ == "__main__":
    asyncio.run(main())
