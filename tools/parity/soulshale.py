"""Replays Soulshale's recorded vanilla scenarios on Puffkin and compares every tick.

See the section on Soulshale's scenarios in README.md.
"""

import argparse
import collections
import concurrent.futures
import json
import os
import struct
import subprocess
import sys
from pathlib import Path

ASPECTS = (
    "blocks",
    "block_entities",
    "light",
    "ticks",
    "presence",
    "items",
    "health",
    "player",
    "target",
    "position",
    "motion",
    "rotation",
)
WORLD_ASPECTS = {"blocks", "block_entities", "light", "presence", "items", "health", "player"}
# Vanilla's natural spawning needs minutes of loaded chunks around a player.
SLOW = ("mob_928_natural_spawn", "mob_natural_spawn")
EXACT = 10**9
NO_COMPONENTS = '"components":{},'


def f64(bits):
    return struct.unpack("<d", struct.pack("<q", bits))[0]


def f32(bits):
    return struct.unpack("<f", struct.pack("<i", bits))[0]


def suite(root):
    return root / "crates/soulshale-test"


def scenario_names(root, only):
    names = []
    for path in sorted((suite(root) / "scenarios").glob("*.json")):
        name = path.stem
        recorded = (suite(root) / "goldens/scenarios" / path.name).exists()
        if only:
            wanted = any(name == o or (o.endswith("*") and name.startswith(o[:-1])) for o in only)
        else:
            wanted = not name.startswith(SLOW)
        if not recorded or not wanted:
            continue
        scenario = json.loads(path.read_text(encoding="utf-8"))
        if "snapshot" not in scenario.get("world", {}):
            names.append((scenario["ticks"], name))
    return [name for _, name in sorted(names, reverse=True)]


def replay(binary, scenarios, out, name, limit, env=None):
    """Runs a scenario in its own process, so a crash only costs that one."""
    trace = out / f"{name}.json"
    trace.unlink(missing_ok=True)
    command = [str(binary), str(scenarios), str(out), name]
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    try:
        code = subprocess.run(command, **quiet, timeout=limit, env=env).returncode
    except subprocess.TimeoutExpired:
        code = "timeout"
    if not trace.exists():
        trace.write_text(json.dumps({"error": f"crashed: {code}"}), encoding="utf-8")


def run(binary, root, out, only, jobs, limit):
    out.mkdir(parents=True, exist_ok=True)
    names = scenario_names(root, only)
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        list(pool.map(lambda name: replay(binary, suite(root) / "scenarios", out, name, limit), names))
    return names


def frames(trace):
    """Yields each frame with the full block grid and a function from grid index to position."""
    corners = list(zip(*trace["region"]))
    x0, y0, z0 = (min(axis) for axis in corners)
    x1, _, z1 = (max(axis) for axis in corners)
    palette, width, depth, grid = trace["palette"], x1 - x0 + 1, z1 - z0 + 1, []
    for frame in trace["frames"]:
        if "blocks" in frame:
            runs, grid = frame["blocks"], []
            for i in range(0, len(runs), 2):
                grid.extend([palette[runs[i + 1]]] * runs[i])
        else:
            for x, y, z, state in frame["changes"]:
                grid[((y - y0) * depth + (z - z0)) * width + (x - x0)] = palette[state]
        yield frame, grid, lambda i: (x0 + i % width, y0 + i // (width * depth), z0 + i // width % depth)


def entities(frame):
    return [
        (e[0], [f64(v) for v in e[1:4]], [f64(v) for v in e[4:7]], e[7] if len(e) > 7 else {})
        for e in frame["entities"]
    ]


def label(entity):
    data = entity[3]
    return data.get("name") or entity[0] + (f":{data['item']}" if "item" in data else "")


def match(expected, got):
    """Pairs entities by name, and those without one with the nearest of the same type."""
    named = {e[3]["name"]: e for e in got if e[3].get("name")}
    unnamed = [e for e in got if not e[3].get("name")]
    pairs, missing = [], []
    for e in sorted(expected, key=lambda e: not e[3].get("name")):
        if e[3].get("name"):
            other = named.pop(e[3]["name"], None)
        else:
            same_type = [g for g in unnamed if g[0] == e[0]]
            same_item = [g for g in same_type if g[3].get("item") == e[3].get("item")]
            distance = lambda g: sum((a - b) ** 2 for a, b in zip(e[1], g[1]))
            other = min(same_item or same_type, key=distance, default=None)
            if other:
                unnamed.remove(other)
        if other:
            pairs.append((e, other))
        else:
            missing.append(e)
    return pairs, missing, list(named.values()) + unnamed


def differs(expected, got, tolerance=1e-6):
    return any(abs(a - b) > tolerance for a, b in zip(expected, got))


def expand(runs):
    return [value for i in range(0, len(runs), 2) for value in [runs[i + 1]] * runs[i]]


def compare(vanilla, ours):
    """The first difference of each aspect as {aspect: [tick, text]}."""
    first = {}

    def note(aspect, tick, text):
        first.setdefault(aspect, [tick, text.replace("minecraft:", "")])

    for (g, blocks, at), (o, our_blocks, _) in zip(frames(vanilla), frames(ours)):
        tick = g["tick"]
        if "blocks" not in first and blocks != our_blocks:
            changed = [i for i, pair in enumerate(zip(blocks, our_blocks)) if pair[0] != pair[1]]
            i = changed[0]
            note("blocks", tick, f"{len(changed)} blocks, {at(i)}: expected {blocks[i]}, got {our_blocks[i]}")
        for kind in ("block_ticks", "fluid_ticks"):
            a, b = sorted(map(tuple, g[kind])), sorted(map(tuple, o[kind]))
            if a != b:
                missing, extra = [x for x in a if x not in b][:2], [x for x in b if x not in a][:2]
                note("ticks", tick, f"{kind}: missing {missing}, extra {extra}")
        if "block_entities" in g:
            # Only one side writes an empty list of components, which loads the same.
            want, have = ([e.replace(NO_COMPONENTS, "") for e in f["block_entities"]] for f in (g, o))
            missing, extra = [e for e in want if e not in have], [e for e in have if e not in want]
            if missing or extra:
                note("block_entities", tick, f"missing {missing[:2]}, extra {extra[:2]}")
        if "light" in g and g["light"] != o["light"]:
            pair = zip(expand(g["light"]), expand(o["light"]))
            changed = [(i, a, b) for i, (a, b) in enumerate(pair) if a != b]
            i, a, b = changed[0]
            levels = lambda value: f"sky {value >> 4} block {value & 15}"
            note("light", tick, f"{len(changed)} blocks, {at(i)}: expected {levels(a)}, got {levels(b)}")
        pairs, missing, extra = match(entities(g), entities(o))
        if missing or extra:
            missing, extra = [label(e) for e in missing][:4], [label(e) for e in extra][:4]
            note("presence", tick, f"missing {missing}, extra {extra}")
        for e, a in pairs:
            name, want, have = label(e), e[3], a[3]
            stack = lambda d: (d.get("item"), d.get("count"))
            if stack(want) != stack(have):
                note("items", tick, f"{name}: expected {stack(want)}, got {stack(have)}")
            health = lambda d: (f32(d["hp"]) if "hp" in d else None, d.get("death"))
            if health(want) != health(have):
                note("health", tick, f"{name}: expected {health(want)}, got {health(have)}")
            for key in ("food", "hands", "inv"):
                if key in want and want[key] != have.get(key):
                    note("player", tick, f"{name}.{key}: expected {want[key]}, got {have.get(key)}")
            if want.get("target") != have.get("target"):
                note("target", tick, f"{name}: expected {want.get('target')}, got {have.get('target')}")
            if differs(e[1], a[1]):
                note("position", tick, f"{name}: expected {e[1]}, got {a[1]}")
            if differs(e[2], a[2]):
                note("motion", tick, f"{name}: expected {e[2]}, got {a[2]}")
            if "rot" in want and "rot" in have:
                x, y = [f32(v) for v in want["rot"]], [f32(v) for v in have["rot"]]
                turned = [(p - q + 180) % 360 - 180 for p, q in zip(x, y)]
                if len(x) != len(y) or any(abs(angle) > 1e-3 for angle in turned):
                    note("rotation", tick, f"{name}: expected {x}, got {y}")
    return first


def report(root, out, names):
    results = {}
    for name in names:
        ours = json.loads((out / f"{name}.json").read_text(encoding="utf-8"))
        if "error" in ours:
            results[name] = {"error": ours["error"]}
            continue
        recording = suite(root) / "goldens/scenarios" / f"{name}.json"
        results[name] = compare(json.loads(recording.read_text(encoding="utf-8")), ours)
    return results


def summary(results):
    ran = [r for r in results.values() if "error" not in r]
    print(f"{len(ran)} of {len(results)} scenarios ran")
    print(f"{'exact':>10} {sum(not r for r in ran)}")
    print(f"{'gameplay':>10} {sum(not WORLD_ASPECTS & set(r) for r in ran)}")
    for aspect in ASPECTS:
        print(f"{aspect:>10} {sum(aspect not in r for r in ran)}")


def repeat(args):
    """Lists what is better or worse in every one of several runs, which random draws are not."""
    seen = collections.defaultdict(lambda: {"old": [], "new": []})
    texts = {}
    for side, binary in (("old", args.old), ("new", args.new)):
        for i in range(args.count):
            out = args.out / f"{side}-{i}"
            names = run(binary, args.soulshale, out, args.names, args.jobs, args.limit)
            for name, result in report(args.soulshale, out, names).items():
                for aspect in ASPECTS if "error" not in result else ():
                    tick, text = result.get(aspect, (EXACT, ""))
                    seen[name, aspect][side].append(tick)
                    if side == "new":
                        texts[name, aspect] = text
    show = lambda ticks: " ".join("exact" if t == EXACT else str(t) for t in ticks)
    for title, better in (("Worse", False), ("Better", True)):
        print(title)
        for key, sides in sorted(seen.items()):
            old, new = sides["old"], sides["new"]
            if not old or not new:
                continue
            if max(old) < min(new) if better else max(new) < min(old):
                print(f"  {key[0]} {key[1]}: {show(old)} -> {show(new)} {texts[key]}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("run", "repeat"):
        command = commands.add_parser(name)
        command.add_argument("--soulshale", type=Path, required=True, help="Soulshale checkout")
        command.add_argument("--out", type=Path, required=True, help="folder for the traces")
        command.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2))
        command.add_argument("--limit", type=int, default=120, help="seconds per scenario")
        if name == "run":
            command.add_argument("--binary", type=Path, required=True, help="scenario_replay example")
            command.add_argument("--details", action="store_true", help="print the first differences")
        else:
            command.add_argument("--old", type=Path, required=True, help="example of the start commit")
            command.add_argument("--new", type=Path, required=True, help="example of the change")
            command.add_argument("--count", type=int, default=4)
        command.add_argument("names", nargs="*", help="scenario names, or beginnings with a *")
    args = parser.parse_args()
    if args.command == "repeat":
        repeat(args)
        return
    names = run(args.binary, args.soulshale, args.out, args.names, args.jobs, args.limit)
    results = report(args.soulshale, args.out, names)
    if args.details:
        for name, result in results.items():
            for aspect, value in result.items():
                print(f"{name} {aspect}: {value}")
    summary(results)


if __name__ == "__main__":
    sys.exit(main())
