"""Record vanilla observations, replay saved cases and run seeded differential tests."""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

from scenarios import quick, randomized

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
RECORDER = HERE / "VanillaRecorder.java"
GOLDEN = HERE / "quick.json"
VERSION = "26.4.1"
JAR_SHA256 = "ca9ff6a1b27e603d4abb3660eb00884019675471f8cfe99a4f4659d2c79ffa96"
FORMAT = 1
MAX_CASES = 64
BLOCKS = {
    "stone",
    "air",
    "redstone_lamp",
    "redstone_block",
    "repeater",
    "powered_rail",
    "activator_rail",
    "hopper",
    "barrel",
    "comparator",
    "piston",
    "sticky_piston",
    "copper_bulb",
    "oak_trapdoor",
    "oak_fence_gate",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(value):
    return hashlib.sha256(
        json.dumps(
            value, sort_keys=True, separators=(",", ":"), allow_nan=False
        ).encode()
    ).hexdigest()


def header():
    build = (ROOT / "crates/pumpkin-data/build.rs").read_text(encoding="utf-8")
    require(
        f'const MC_VERSION: &str = "{VERSION}";' in build,
        "Minecraft version changed. Review the recorder and refresh its pin.",
    )
    return {
        "format": FORMAT,
        "minecraft": VERSION,
        "server_sha256": JAR_SHA256,
        "recorder_sha256": hashlib.sha256(
            RECORDER.read_text(encoding="utf-8").encode()
        ).hexdigest(),
    }


def integer(x, lo, hi):
    return type(x) is int and lo <= x <= hi


def position(p):
    return (
        isinstance(p, list)
        and len(p) == 3
        and integer(p[0], 1, 14)
        and integer(p[1], 0, 15)
        and integer(p[2], 1, 14)
    )


def validate(cases):
    require(
        isinstance(cases, list) and 1 <= len(cases) <= MAX_CASES,
        "expected 1 to 64 scenarios",
    )
    lanes = set()
    names = set()
    cells = 0
    for case in cases:
        require(
            isinstance(case, dict)
            and set(case) == {"name", "lane", "ticks", "actions", "watch"},
            "invalid scenario fields",
        )
        name = case["name"]
        require(
            isinstance(name, str)
            and re.fullmatch(r"[a-z0-9_-]{1,80}", name)
            and name not in names,
            "invalid or duplicate scenario name",
        )
        names.add(name)
        lane = case["lane"]
        require(
            integer(lane, 0, 63) and lane not in lanes,
            f"{name}: invalid or duplicate lane",
        )
        lanes.add(lane)
        ticks = case["ticks"]
        require(integer(ticks, 1, 1200), f"{name}: invalid duration")
        watch = case["watch"]
        require(
            isinstance(watch, list)
            and 1 <= len(watch) <= 64
            and all(map(position, watch)),
            f"{name}: invalid probes",
        )
        cells += len(watch) * (ticks + 1)
        require(cells <= 500_000, "too many observations in one batch")
        actions = case["actions"]
        require(
            isinstance(actions, list) and 1 <= len(actions) <= 256,
            f"{name}: invalid actions",
        )
        for a in actions:
            require(
                isinstance(a, dict)
                and set(a) in ({"tick", "pos", "block"}, {"tick", "pos", "stones"}),
                f"{name}: invalid action",
            )
            require(
                integer(a["tick"], 0, ticks) and position(a["pos"]),
                f"{name}: invalid tick or position",
            )
            if "block" in a:
                require(
                    isinstance(a["block"], str) and a["block"] in BLOCKS,
                    f"{name}: unsupported block",
                )
            else:
                require(integer(a["stones"], 1, 64), f"{name}: invalid stone count")


def check_frames(cases, traces):
    require(
        isinstance(traces, list) and len(traces) == len(cases),
        "incomplete scenario batch",
    )
    for case, frames in zip(cases, traces, strict=True):
        name = case["name"]
        require(
            isinstance(frames, list) and len(frames) == case["ticks"] + 1,
            f"{name}: incomplete ticks",
        )
        for row in frames:
            require(
                isinstance(row, list) and len(row) == len(case["watch"]),
                f"{name}: incomplete probes",
            )
            for pair in row:
                require(
                    isinstance(pair, list)
                    and len(pair) == 2
                    and integer(pair[0], 0, 65535)
                    and integer(pair[1], -1, 1728),
                    f"{name}: invalid state or inventory",
                )


def bundle(cases, traces):
    validate(cases)
    check_frames(cases, traces)
    return {
        **header(),
        "cases": cases,
        "expected": traces,
        "sha256": digest([cases, traces]),
    }


def unpack(record):
    require(
        isinstance(record, dict)
        and all(record.get(k) == v for k, v in header().items()),
        "stale version or recorder",
    )
    cases = record.get("cases")
    traces = record.get("expected")
    validate(cases)
    check_frames(cases, traces)
    require(
        record.get("sha256") == digest([cases, traces]),
        "changed scenario or reference data",
    )
    return cases, traces


def run(cmd, root):
    try:
        subprocess.run(
            cmd,
            cwd=root,
            check=True,
            timeout=240,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as exc:
        log = (exc.stdout or b"").decode(errors="replace")[-3000:]
        reason = (
            "timed out"
            if isinstance(exc, subprocess.TimeoutExpired)
            else f"exited {exc.returncode}"
        )
        raise ValueError(f"{cmd[0]} {reason}\n{log}") from exc


def driver(cases, *, jar=None, binary=None):
    validate(cases)
    with tempfile.TemporaryDirectory(prefix="blazekin-parity-") as directory:
        root = Path(directory)
        (root / "in.json").write_text(json.dumps(cases), encoding="utf-8")
        if jar is not None:
            # Use only the pinned Mojang bundler. No third-party launcher or network access.
            with jar.open("rb") as stream:
                require(
                    hashlib.file_digest(stream, "sha256").hexdigest() == JAR_SHA256,
                    f"expected official {VERSION} server JAR",
                )
                with zipfile.ZipFile(stream) as z:
                    cp = [str(root)]
                    for entry in z.namelist():
                        if entry.endswith(".jar") and entry.startswith(
                            ("META-INF/versions/", "META-INF/libraries/")
                        ):
                            dest = root / f"{len(cp)}.jar"
                            dest.write_bytes(z.read(entry))
                            cp.append(str(dest))
            path = os.pathsep.join(cp)
            run(
                ["javac", "-proc:none", "-cp", path, "-d", str(root), str(RECORDER)],
                root,
            )
            cmd = [
                "java",
                "-XX:ActiveProcessorCount=6",
                "-Xmx2g",
                "-cp",
                path,
                "VanillaRecorder",
            ]
        else:
            cmd = [str(binary.resolve(strict=True))]
        run([*cmd, "in.json", "out.json"], root)
        traces = json.loads((root / "out.json").read_text(encoding="utf-8"))
        check_frames(cases, traces)
        return traces


def compare(cases, expected, actual):
    check_frames(cases, expected)
    check_frames(cases, actual)
    failures = []
    for case, want, got in zip(cases, expected, actual, strict=True):
        for tick, (left, right) in enumerate(zip(want, got, strict=True)):
            if left == right:
                continue
            index = next(i for i, pair in enumerate(left) if pair != right[i])
            failures.append(
                {
                    "name": case["name"],
                    "tick": tick,
                    "pos": case["watch"][index],
                    "vanilla": left[index],
                    "blazekin": right[index],
                }
            )
            break
    return sorted(failures, key=lambda entry: entry["tick"])


def write_record(path, record):
    # Keep one trace per line so unchanged ticks and order stay explicit.
    lines = []
    for k, v in record.items():
        data = json.dumps(v, ensure_ascii=True)
        if k in ("cases", "expected"):
            data = (
                "[\n    "
                + ",\n    ".join(json.dumps(item, separators=(",", ":")) for item in v)
                + "\n  ]"
            )
        lines.append(f'  "{k}": {data}')
    path.write_text("{\n" + ",\n".join(lines) + "\n}\n", encoding="utf-8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    record = modes.add_parser(
        "record", help="record quick cases or a JSON list of scenarios"
    )
    record.add_argument("--input", type=Path)
    record.add_argument("--output", type=Path, required=True)
    replay = modes.add_parser("replay", help="replay an exact saved recording")
    replay.add_argument("recording", type=Path)
    smoke = modes.add_parser("quick", help="check freshness and replay committed cases")
    modes.add_parser("check", help="check committed recordings without either server")
    fuzz = modes.add_parser(
        "fuzz", help="compare a seeded randomized batch on both servers"
    )
    fuzz.add_argument("--seed", type=int, required=True)
    fuzz.add_argument("--count", type=int, default=20)
    fuzz.add_argument("--failures", type=Path, default=ROOT / "target/parity-failures")
    for mode in (record, fuzz):
        mode.add_argument("--jar", type=Path, required=True)
        mode.add_argument(
            "--accept-eula",
            action="store_true",
            required=True,
            help="confirm acceptance of the Minecraft EULA",
        )
    for mode in (replay, smoke, fuzz):
        mode.add_argument(
            "--binary",
            type=Path,
            default=Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
            / "debug/examples"
            / ("parity_replay.exe" if os.name == "nt" else "parity_replay"),
        )
    args = parser.parse_args()
    if args.mode == "record":
        cases = (
            json.loads(args.input.read_text(encoding="utf-8"))
            if args.input
            else quick()
        )
        ref = driver(cases, jar=args.jar)
        write_record(args.output, bundle(cases, ref))
        print(f"Recorded {len(cases)} vanilla {VERSION} cases in {args.output}")
        return 0
    if args.mode == "fuzz":
        require(1 <= args.count <= MAX_CASES, "count must be 1..64")
        require(0 <= args.seed < 2**64, "expected an unsigned 64-bit seed")
        cases = randomized(args.seed, args.count)
        print(f"seed={args.seed} cases={len(cases)}", flush=True)
        ref = driver(cases, jar=args.jar)
    else:
        path = args.recording if args.mode == "replay" else GOLDEN
        cases, ref = unpack(json.loads(path.read_text(encoding="utf-8")))
        if args.mode != "replay":
            require(cases == quick(), "quick scenarios changed: re-record from vanilla")
        if args.mode == "check":
            print(f"Fresh: {len(cases)} cases for {VERSION}")
            return 0
    actual = driver(cases, binary=args.binary)
    failures = compare(cases, ref, actual)
    for failure in failures:
        print(json.dumps(failure), file=sys.stderr)
    if failures and args.mode == "fuzz":
        args.failures.mkdir(parents=True, exist_ok=True)
        path = args.failures / f"seed-{args.seed}-{args.count}.json"
        write_record(path, bundle(cases, ref))
        print(f"Replay with: {sys.executable} {Path(__file__)} replay {path}")
    samples = sum(len(c["watch"]) * (c["ticks"] + 1) for c in cases)
    print(
        f"{len(cases) - len(failures)}/{len(cases)} matched, {samples} observations, {len(failures)} differences"
    )
    return int(bool(failures))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError) as error:
        sys.exit(f"parity: {error}")
