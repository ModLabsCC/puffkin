#!/usr/bin/env python3
"""Measure Linux RSS, proportional set size and private pages across idle servers."""

import argparse
import asyncio
import json
import re
import tempfile
import time
from contextlib import AsyncExitStack
from pathlib import Path
from types import SimpleNamespace

import load
from hosting import rust_server


def mem(proc):
    d = {
        k: float(v) / 1024
        for k, v in re.findall(
            r"^(Rss|Pss|Private_Clean|Private_Dirty):\s+(\d+)",
            Path(f"/proc/{proc.pid}/smaps_rollup").read_text(),
            re.M,
        )
    }
    return [d["Rss"], d["Pss"], d["Private_Dirty"] + d["Private_Clean"]]


async def fleet(opts, root):
    engine = opts.engine
    binary = opts.binary
    n = opts.instances
    async with AsyncExitStack() as stack:
        data = []
        for i in range(n):
            folder = root / f"farm-{engine}-{i}"
            cfg = SimpleNamespace(
                view_distance=8,
                simulation_distance=5,
                tick_threads=2,
                java=opts.java,
                bots=5,
                port=opts.port + i,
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
            if engine == "blazefolia":
                load.configure(folder, cfg)
                ctx = load.Server(folder, binary, cfg)
            else:
                folder.mkdir()
                ctx = rust_server(folder, binary, cfg.port, cfg.server_cpus)
            r = await stack.enter_async_context(ctx)
            data.append(r)
        await asyncio.sleep(10)
        before = time.monotonic()
        cpu = sum(load.process_sample(r.proc.pid)[1] for r in data)
        await asyncio.sleep(10)
        cores = (sum(load.process_sample(r.proc.pid)[1] for r in data) - cpu) / (
            time.monotonic() - before
        )
        obj = dict(
            engine=engine,
            ready_s=[
                getattr(r, "ready", getattr(r, "ready_seconds", None)) for r in data
            ],
            mem=[mem(r.proc) for r in data],
            cores=cores,
        )
    if not all(
        r.proc.returncode == 0
        and not any("ERROR" in line or "panicked" in line for line in r.lines)
        for r in data
    ):
        raise RuntimeError("unclean shutdown or server errors")
    print(json.dumps(obj), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("engine", choices=["pumpkin", "blazekin", "blazefolia"])
    parser.add_argument("binary", type=lambda s: Path(s).resolve(strict=True))
    parser.add_argument("--mojang", type=lambda s: Path(s).resolve(strict=True))
    parser.add_argument("--java", default="java")
    parser.add_argument("--server-cpus", default="0-7")
    parser.add_argument("--instances", type=int, default=4)
    parser.add_argument("--port", default=26973, type=int)
    parser.add_argument("--accept-eula", action="store_true")
    opts = parser.parse_args()
    if opts.engine == "blazefolia" and not (opts.accept_eula and opts.mojang):
        parser.error("BlazeFolia needs --accept-eula and --mojang")
    if opts.instances < 1 or not 1 <= opts.port <= 65536 - opts.instances:
        parser.error("invalid instance count or port range")
    with tempfile.TemporaryDirectory(prefix="blazekin-fleet-") as tmp:
        asyncio.run(fleet(opts, Path(tmp)))


if __name__ == "__main__":
    main()
