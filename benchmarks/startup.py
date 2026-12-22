#!/usr/bin/env python3
"""Compare Rust servers from process launch through a valid Java status response."""

import argparse
import asyncio
import json
import struct
import tempfile
import time
from pathlib import Path

import load
from hosting import rust_server


async def startup(opts, root):
    mod = load.import_bots(root)
    data = []
    for i in range(10):
        for engine in (
            ["pumpkin", "blazekin"] if i % 2 == 0 else ["blazekin", "pumpkin"]
        ):
            folder = root / f"start-{engine}-{i}"
            folder.mkdir()
            start = time.monotonic()
            async with rust_server(
                folder, getattr(opts, engine), opts.port, opts.cpus
            ) as r:
                async with asyncio.timeout(5):
                    reader, writer = await asyncio.open_connection(
                        "127.0.0.1", opts.port
                    )
                    hs = (
                        b"\0"
                        + mod.pack_varint(779)
                        + mod.pack_string("localhost")
                        + struct.pack(">H", opts.port)
                        + b"\1"
                    )
                    writer.write(mod.pack_varint(len(hs)) + hs + b"\1\0")
                    await writer.drain()
                    size = await mod.read_varint_stream(reader)
                    packet = await reader.readexactly(size)
                    elapsed = time.monotonic() - start
                    if packet[0] != 0:
                        raise ValueError("unexpected packet type")
                    length, off = mod.unpack_varint_from_bytes(packet, 1)
                    obj = json.loads(packet[off : off + length])
                    if obj["version"]["protocol"] != 779:
                        raise ValueError("expected protocol 779")
                    writer.close()
                    await writer.wait_closed()
                data.append(
                    {
                        "engine": engine,
                        "log_ms": r.ready * 1000,
                        "status_ms": elapsed * 1000,
                    }
                )
    print(json.dumps(data))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ["pumpkin", "blazekin"]:
        parser.add_argument(name, type=lambda v: Path(v).resolve(strict=True))
    parser.add_argument("--cpus", default="0-1")
    parser.add_argument("--port", type=int, default=26986)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="blazekin-status-") as tmp:
        asyncio.run(startup(args, Path(tmp)))
