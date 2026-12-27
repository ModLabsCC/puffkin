"""Turns the recordings, replays and coverage of coverage.py into the parity report."""

import bisect
import collections
import json
import math
import re
import shutil
import subprocess
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import soulshale
import vanilla

HERE = Path(__file__).resolve().parent
REPOSITORY = HERE.parents[1]
# What the report says about a line. A line counts for the best scenario that ran it, except that
# a reproducible difference outweighs one that depends on random numbers.
STATES = ("verified", "off", "random", "unsupported", "untested")
VERIFIED, OFF, RANDOM, UNSUPPORTED, UNTESTED = range(len(STATES))
# A strict match covers everything we compare, the other one only what players notice at once.
LEVELS = ("everything", "gameplay")
SUSPECTS = 8
CHUNK_ASPECTS = ("blocks", "biomes", "heights", "block_entities", "post_processing", "scheduled_ticks")

# The categories, their order and the code left out follow `xtask/src/coverage.rs` of Soulshale
# (Apache-2.0), so that both reports can be read side by side.
SYSTEMS = {
    "entity AI": True,
    "mobs": True,
    "player": True,
    "entities": True,
    "combat": True,
    "projectiles": True,
    "vehicles": True,
    "effects, enchantments & potions": True,
    "items": True,
    "inventory & crafting": True,
    "villager trading": True,
    "blocks": True,
    "block entities": True,
    "redstone": True,
    "fluids": True,
    "world & level": True,
    "chunks, lighting & level loading": True,
    "commands": True,
    "advancements & statistics": True,
    "loot": True,
    "scoreboard, teams & boss bars": True,
    "data packs & registries": True,
    "world generation": True,
    "storage & data fixing": False,
    "network": False,
    "infrastructure": False,
}
REDSTONE = (
    "Redstone Piston Diode Repeater Comparator Observer Lever Button PressurePlate Dispenser Dropper "
    "DaylightDetector TargetBlock TripWire Hopper Crafter Rail NoteBlock Sculk CopperBulb"
).split()
RULES = (
    ("entity AI", "world/entity/ai/ world/entity/schedule/ world/level/pathfinder/"),
    ("vehicles", "world/entity/vehicle/"),
    ("projectiles", "world/entity/projectile/"),
    (
        "mobs",
        "world/entity/monster/ world/entity/animal/ world/entity/npc/ world/entity/boss/ "
        "world/entity/ambient/ world/entity/raid/",
    ),
    (
        "player",
        "world/entity/player/ server/level/ServerPlayer server/network/ServerGamePacketListenerImpl "
        "server/players/ world/food/",
    ),
    ("combat", "world/damagesource/"),
    ("effects, enchantments & potions", "world/effect/ world/item/enchantment/ world/item/alchemy/"),
    ("entities", "world/entity/"),
    ("inventory & crafting", "world/inventory/ world/item/crafting/ world/Container world/SimpleContainer"),
    ("villager trading", "world/item/trading/"),
    ("items", "world/item/"),
    ("redstone", "world/level/redstone/ world/level/block/piston/"),
    ("fluids", "world/level/material/"),
    ("block entities", "world/level/block/entity/"),
    ("blocks", "world/level/block/"),
    ("world generation", "world/level/levelgen/ world/level/biome/ data/worldgen/"),
    ("loot", "world/level/storage/loot/"),
    (
        "storage & data fixing",
        "world/level/storage/ world/level/chunk/storage/ world/level/chunk/UpgradeData nbt/ util/datafix/",
    ),
    ("chunks, lighting & level loading", "world/level/chunk/ world/level/lighting/ server/level/"),
    ("commands", "commands/ server/commands/"),
    ("advancements & statistics", "advancements/ stats/"),
    (
        "scoreboard, teams & boss bars",
        "world/scores/ server/bossevents/ server/ServerScoreboard world/BossEvent",
    ),
    ("world & level", "world/"),
    (
        "data packs & registries",
        "tags/ resources/ core/ server/packs/ server/ReloadableServerResources server/ServerFunction "
        "server/ServerAdvancementManager",
    ),
    ("network", "network/ server/network/"),
)
RULES = tuple((system, tuple(prefixes.split())) for system, prefixes in RULES)
NOT_IN_GAME = tuple(
    f"net/minecraft/{name}"
    for name in (
        "world/item/trading/VillagerTrades",
        "world/item/trading/TradeRebalanceVillagerTrades",
        "world/item/trading/VillagerTrade$Builder",
        "server/commands/ChaseCommand",
        "server/commands/RaidCommand",
        "server/commands/DebugPathCommand",
        "server/commands/DebugMobSpawningCommand",
        "server/commands/WardenSpawnTrackerCommand",
        "server/commands/SpawnArmorTrimsCommand",
        "server/commands/ServerPackCommand",
        "server/commands/DebugConfigCommand",
        "world/level/block/entity/vault/VaultBlockEntity$Client",
        # Profiler reports, player files from before 1.7.6 and names looked up at Mojang.
        "server/commands/DebugCommand",
        "server/commands/PerfCommand",
        "server/commands/JfrCommand",
        "world/level/block/state/SolidDebugger",
        "server/packs/resources/ProfiledReloadInstance",
        "server/players/CachedUserNameToIdResolver",
        "server/players/OldUsersConverter",
        # How a client writes numbers in its list of statistics.
        "stats/StatFormatter",
        # Which symbolic links the world folder may have.
        "world/level/validation/PathAllowList",
        "world/level/validation/DirectoryValidator",
    )
)


def system(name):
    path = name.removeprefix("net/minecraft/")
    simple = path.rsplit("/", 1)[-1]
    if path.startswith("world/level/block/"):
        if any(word in simple for word in REDSTONE):
            return "redstone"
        if simple.startswith(("LiquidBlock", "BubbleColumn")):
            return "fluids"
    return next((s for s, prefixes in RULES if path.startswith(prefixes)), "infrastructure")


def in_game(name):
    if name.startswith("net/minecraft/world/item/CreativeModeTab"):
        return False
    return not any(name == n or name.startswith(n + "$") for n in NOT_IN_GAME)


LEFT_OUT = ("BootstrapContext", "ByteBuf;", "StreamCodec;")


def counted(methods):
    """Leaves out what a running server never uses and how packets are written."""
    datagen = any(m[0] == "bootstrap" and "BootstrapContext" in m[1] for m in methods)
    for method in methods:
        name, desc = method[:2]
        if name in ("toString", "<clinit>") or any(word in desc for word in LEFT_OUT):
            continue
        if datagen and name.startswith("lambda$bootstrap$"):
            continue
        yield method


def verdict(job):
    """Compares every replay of one scenario with its recording."""
    name, path, recording, traces = job
    scenario, expected = (json.loads(p.read_text(encoding="utf-8")) for p in (path, recording))
    runs, errors = [], []
    for trace in traces:
        ours = json.loads(trace.read_text(encoding="utf-8"))
        if "error" in ours:
            errors.append(ours["error"])
        else:
            runs.append(soulshale.compare(expected, ours, scenario.get("prepared", -1)))
    out = {"name": name, "ticks": len(expected["frames"]) - 1, "differences": []}
    if not runs:
        out["error"] = errors[0]
        # Our runner says what it cannot do. Everything else is Puffkin's own, like a crash.
        out["states"] = [UNSUPPORTED if errors[0].startswith("unsupported") else OFF] * len(LEVELS)
        return out
    for aspect in soulshale.ASPECTS:
        seen = [run[aspect] for run in runs if aspect in run]
        if seen:
            same = len(seen) == len(traces) and all(value == seen[0] for value in seen)
            tick, text = min(seen)
            out["differences"].append([aspect, tick, text[:400], same])
    out["differences"].sort(key=lambda difference: difference[1])
    out["states"] = []
    for level in LEVELS:
        found = [
            d for d in out["differences"] if level == LEVELS[0] or d[0] in soulshale.WORLD_ASPECTS
        ]
        out["states"].append(OFF if errors or any(d[3] for d in found) else RANDOM if found else VERIFIED)
    if errors:
        out["error"] = f"{len(errors)} of {len(traces)} runs: {errors[0]}"
    return out


def area_verdict(name, trace):
    area = json.loads(trace.read_text(encoding="utf-8"))
    out = {"name": name, "ticks": 0, "differences": []}
    if "error" in area:
        return {**out, "error": area["error"], "states": [OFF] * len(LEVELS)}
    for aspect in CHUNK_ASPECTS:
        wrong = [c for c in area["chunks"] if chunk_differs(c, aspect)]
        if wrong:
            text = f"{len(wrong)} of {len(area['chunks'])} chunks differ"
            if aspect == "blocks":
                swaps = ", ".join(f"{b} for {a} ({n})" for a, b, n in wrong[0]["swaps"][:3])
                text += f", in {wrong[0]['x']} {wrong[0]['z']}: {swaps}".replace("minecraft:", "")
            out["differences"].append([aspect, 0, text, True])
    out["states"] = [OFF if out["differences"] else VERIFIED] * len(LEVELS)
    return out


def chunk_differs(chunk, aspect):
    if aspect == "block_entities":
        return any(chunk[key] for key in ("block_entities_missing", "block_entities_extra", "block_entity_data"))
    return bool(chunk[aspect])


class Scenarios:
    """The verdicts, and what they say about code that a set of scenarios ran."""

    def __init__(self, verdicts):
        self.names = list(verdicts)
        self.bit = {name: 1 << i for i, name in enumerate(self.names)}
        self.idle = self.bit[vanilla.IDLE]
        self.masks = [[0] * len(STATES) for _ in LEVELS]
        for name, result in verdicts.items():
            if name != vanilla.IDLE:
                for level, state in enumerate(result["states"]):
                    self.masks[level][state] |= self.bit[name]

    def state(self, ran, level):
        masks = self.masks[level]
        return next((s for s in range(UNTESTED) if ran & masks[s]), UNTESTED)

    def counts(self, ran):
        """How many scenarios ran it and how many of them match, per level."""
        ran &= ~self.idle
        return [ran.bit_count(), *((ran & masks[VERIFIED]).bit_count() for masks in self.masks)]


def snake(name):
    return re.sub(r"(?<=[a-z0-9])(?=[A-Z])|(?<=[A-Z])(?=[A-Z][a-z])", "_", name).lower()


def vanilla_classes(covered, scenarios):
    """`{outer class: {method: [line weights per level and state, scenarios that ran it]}}`."""
    order = [scenarios.bit.get(name, 0) for name in covered["scenarios"]]
    sets = []
    for text in covered["sets"]:
        value, ran = int(text, 16), 0
        while value:
            low = value & -value
            ran |= order[low.bit_length() - 1]
            value ^= low
        sets.append(ran)
    states = [[scenarios.state(ran, level) for level in range(len(LEVELS))] for ran in sets]
    classes, startup = {}, 0
    for name, methods in covered["classes"].items():
        if not in_game(name):
            continue
        outer, _, inner = name.partition("$")
        for method in counted(methods):
            label = re.sub(r"^lambda\$(.+)\$\d+$", r"\1", method[0])
            label = "constructor" if label == "<init>" else label
            label = f"{inner.replace('$', '.')}.{label}" if inner else label
            weights, ran = [[0] * len(STATES) for _ in LEVELS], 0
            for _, instructions, index in zip(*[iter(method[2:])] * 3):
                if sets[index] & scenarios.idle:
                    startup += instructions
                    continue
                ran |= sets[index]
                for level, state in enumerate(states[index]):
                    weights[level][state] += instructions
            if any(weights[0]):
                entry = classes.setdefault(outer, {}).setdefault(label, [[[0] * len(STATES) for _ in LEVELS], 0])
                entry[1] |= ran
                for level, line in enumerate(weights):
                    entry[0][level] = [a + b for a, b in zip(entry[0][level], line)]
    return classes, startup


FUNCTION = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe|extern \"C\")\s+)*fn\s+(\w+)")
IMPL = re.compile(r"^(?:impl|trait|pub trait)\b(?:<.*?>)?\s*(.*?)\s*(?:where.*)?\{?$")


def rust_functions(text):
    """The functions of a source file as sorted `(line, name)`, with the type they belong to."""
    owner, functions = "", []
    for number, line in enumerate(text, 1):
        if found := IMPL.match(line):
            target = found[1].split(" for ")[-1]
            owner = re.sub(r"<.*|\s.*|:.*", "", target)
        elif line.startswith("}"):
            owner = ""
        elif found := FUNCTION.match(line):
            inside = owner and line.startswith(" ")
            functions.append((number, f"{owner}::{found[1]}" if inside else found[1]))
    return functions


def puffkin_files(puffkin, profiles, work, scenarios):
    """The state of every line and function of our game code."""
    groups = {"idle": [vanilla.IDLE]}
    for level, masks in enumerate(scenarios.masks):
        for state in (VERIFIED, OFF, RANDOM):
            groups[level, state] = [n for n in scenarios.names if scenarios.bit[n] & masks[state]]
    exported = {}
    for key, names in groups.items():
        label = key if isinstance(key, str) else "-".join(map(str, key))
        exported[key] = puffkin.lines(profiles, names, work / f"merged-{label}")
    ran_by = collections.Counter()
    for name, functions in puffkin.functions(profiles).items():
        for function in functions:
            ran_by[function] |= scenarios.bit.get(name, 0)
    files = {}
    for path, base in exported["idle"].items():
        text = (REPOSITORY / path).read_text(encoding="utf-8").splitlines()
        functions = rust_functions(text)
        starts = [line for line, _ in functions]
        entries = [[name, line, [[0] * len(STATES) for _ in LEVELS], 0] for line, name in functions]
        owner = lambda line: entries[max(0, bisect.bisect_right(starts, line) - 1)]
        lines = {}
        for line, started in base["lines"].items():
            if started:
                lines[line] = "s"
                continue
            states = []
            for level in range(len(LEVELS)):
                hit = (
                    state
                    for state in (VERIFIED, OFF, RANDOM)
                    if exported[level, state].get(path, base)["lines"].get(line)
                )
                states.append(next(hit, UNTESTED))
            lines[line] = "".join(map(str, states))
            if entries:
                for level, state in enumerate(states):
                    owner(line)[2][level][state] += 1
        for line, names in base["functions"].items():
            if entries:
                for name in names:
                    owner(line)[3] |= ran_by[name]
        files[path] = {
            "functions": [e for e in entries if any(e[2][0])],
            "lines": lines,
            "text": text,
        }
    return files


def total(entries):
    """The sum of the weights and the scenarios of `[weights per level, ran]` entries."""
    weights, ran = [[0] * len(STATES) for _ in LEVELS], 0
    for entry_weights, entry_ran in entries:
        ran |= entry_ran
        for level, line in enumerate(entry_weights):
            weights[level] = [a + b for a, b in zip(weights[level], line)]
    return weights, ran


def link(classes, files, scenarios):
    """Guesses which of our files hold a vanilla class: by name, by comments, by shared scenarios."""
    known = collections.defaultdict(list)
    for name in classes:
        known[name.rsplit("/", 1)[-1]].append(name)
    stems, mentions = collections.defaultdict(list), collections.defaultdict(collections.Counter)
    words = collections.defaultdict(list)
    ran = {path: total((f[2], f[3]) for f in file["functions"])[1] for path, file in files.items()}
    for path, file in files.items():
        parts = path.removesuffix(".rs").split("/")
        stem = parts[-2] if parts[-1] == "mod" else parts[-1]
        stems[stem].append(path)
        for word in stem.split("_"):
            words[word].append(path)
        for line in file["text"]:
            comment = line.partition("//")[2]
            for word in set(re.findall(r"\b[A-Z][a-z]+(?:[A-Z][a-z]+)+\b", comment)):
                if word in known:
                    mentions[word][path] += 1
    folders = {
        "Block": "/block/",
        "BlockEntity": "/block/entities/",
        "Item": "/item/",
        "Goal": "/goal/",
        "Command": "/commands/",
        "Commands": "/commands/",
        "Entity": "/entity/",
        "Menu": "",
        "Feature": "/feature/",
        "Structure": "/structure/",
        "Pieces": "/structure/",
    }
    links = {}
    for name, methods in classes.items():
        simple = name.rsplit("/", 1)[-1]
        score = collections.Counter()
        for path in stems[snake(simple)]:
            score[path] += 4
        for suffix, folder in folders.items():
            if simple.endswith(suffix) and simple != suffix:
                for path in stems[snake(simple.removesuffix(suffix))]:
                    score[path] += 4 if folder in path else 0
        if "/entity/" in name:
            for path in stems[snake(simple)]:
                score[path] += "/entity/" in path
        for path, count in mentions[simple].items():
            score[path] += min(3, count)
        for word in snake(simple).split("_"):
            for path in words[word] if len(word) > 3 else ():
                score[path] += 0.5
        class_ran = total(methods.values())[1]
        for path in score:
            either = (class_ran | ran[path]).bit_count()
            score[path] += 3 * (class_ran & ran[path]).bit_count() / either if either else 0
        best = [path for path, value in score.most_common(3) if value >= max(2, score.most_common(1)[0][1] / 2)]
        if best:
            links[name] = best
    return links


def suspects(entries, scenarios):
    """The code that points at each failing scenario: few others run it, and those fail too."""
    everything, gameplay = scenarios.masks
    ranked = collections.defaultdict(list)
    for label, ran in entries:
        if ran & scenarios.idle:
            continue
        # A scenario that only differs in motion or rotation is compared at that level.
        done = 0
        for masks in (gameplay, everything):
            failing = (masks[OFF] | masks[RANDOM]) & ~done
            done |= failing
            failed = (ran & (masks[OFF] | masks[RANDOM])).bit_count()
            passed = (ran & masks[VERIFIED]).bit_count()
            if failed <= passed:
                continue
            rarity = math.log2(len(scenarios.names) / (failed + passed))
            score = failed / (failed + passed + 2) * rarity
            remaining = ran & failing
            while remaining:
                low = remaining & -remaining
                ranked[low].append((score, failed, passed, label))
                remaining ^= low
    top = lambda found: sorted(found, key=lambda f: (-f[0], f[3]))[:SUSPECTS]
    return {
        name: [[label, failed, passed] for _, failed, passed, label in top(ranked[bit])]
        for name, bit in scenarios.bit.items()
        if bit in ranked
    }


def world_generation(areas, traces):
    """The generated chunks by world type and by the structures that reach into them."""
    kinds, structures, swaps = {}, {}, collections.defaultdict(collections.Counter)
    for name in areas:
        area = json.loads((traces / f"{name}.json").read_text(encoding="utf-8"))
        kind = re.sub(r"(_-?\d+)+$", "", name.removeprefix("worldgen_"))
        entry = kinds.setdefault(kind, collections.Counter())
        entry["areas"] += 1
        if "error" in area:
            entry["errors"] += 1
            continue
        for chunk in area["chunks"]:
            entry["chunks"] += 1
            entry["wrong_blocks"] += chunk["blocks"]
            for aspect in CHUNK_ASPECTS:
                entry[aspect] += not chunk_differs(chunk, aspect)
            for vanilla_block, ours, count in chunk["swaps"]:
                swaps[kind][vanilla_block, ours] += count
            for structure in chunk["structures"] or ["none"]:
                seen = structures.setdefault(structure, [0, 0])
                seen[0] += 1
                seen[1] += not chunk["blocks"]
    return {
        "kinds": kinds,
        "structures": structures,
        "swaps": {kind: [[*pair, n] for pair, n in found.most_common(15)] for kind, found in swaps.items()},
    }


def percent(weights):
    whole = sum(weights)
    return 100 * weights[VERIFIED] / whole if whole else 0.0


def markdown(data):
    """The summary for PARITY.md."""
    out = ["| Category | Matches | Differs | Random | Not runnable | No scenario |", "| :-- | --: | --: | --: | --: | --: |"]
    for name, game, weights in data["systems"]:
        if game:
            whole = sum(weights[1]) or 1
            out.append(f"| {name} | " + " | ".join(f"{100 * w / whole:.1f}%" for w in weights[1]) + " |")
    out += ["", "| Vanilla class | Scenarios that match | Matches | Puffkin |", "| :-- | --: | --: | :-- |"]
    worst = sorted(data["classes"], key=lambda c: -(c["w"][1][OFF] + c["w"][1][RANDOM]))[:40]
    for c in worst:
        files = ", ".join(data["files"][i]["path"].split("/src/")[-1] for i in c["files"]) or "none found"
        out.append(f"| {c['name']} | {c['runs'][2]} of {c['runs'][0]} | {percent(c['w'][1]):.0f}% | {files} |")
    return "\n".join(out) + "\n"


def build(work, puffkin, covered, folders, areas, repeat):
    """`folders` names the scenarios and where their files are."""
    traces = work / "traces"
    jobs = [
        (
            name,
            folder / f"{name}.json",
            work / "recorded" / f"{name}.json",
            [traces / str(i) / f"{name}.json" for i in range(repeat)],
        )
        for name, folder in folders.items()
        if (work / "recorded" / f"{name}.json").exists()
    ]
    with ProcessPoolExecutor(puffkin.jobs) as pool:
        verdicts = {result["name"]: result for result in pool.map(verdict, jobs, chunksize=4)}
    for name in areas:
        verdicts[name] = area_verdict(name, traces / "areas" / f"{name}.json")
    scenarios = Scenarios(verdicts)

    classes, startup = vanilla_classes(json.loads(covered.read_text(encoding="utf-8")), scenarios)
    files = puffkin_files(puffkin, work / "profiles", work, scenarios)
    links = link(classes, files, scenarios)

    order = {path: i for i, path in enumerate(sorted(files))}
    short = lambda name: name.removeprefix("net/minecraft/")
    systems = {name: [[0] * len(STATES) for _ in LEVELS] for name in SYSTEMS}
    class_rows = []
    for name, methods in sorted(classes.items()):
        weights, ran = total(methods.values())
        category = system(name)
        for level, line in enumerate(weights):
            systems[category][level] = [a + b for a, b in zip(systems[category][level], line)]
        rows = [[label, w, scenarios.counts(r)] for label, (w, r) in methods.items()]
        rows.sort(key=lambda row: -(row[1][0][OFF] + row[1][0][RANDOM]))
        class_rows.append(
            {
                "name": short(name),
                "system": category,
                "w": weights,
                "runs": scenarios.counts(ran),
                "files": [order[path] for path in links.get(name, [])],
                "methods": rows,
            }
        )
    reverse = collections.defaultdict(list)
    for name, paths in links.items():
        for path in paths:
            reverse[path].append(short(name))

    vanilla_suspects = suspects(
        ((f"{short(name)}.{label}", ran) for name, methods in classes.items() for label, (_, ran) in methods.items()),
        scenarios,
    )
    rust_suspects = suspects(
        (([order[path], f[0], f[1]], f[3]) for path, file in files.items() for f in file["functions"]), scenarios
    )
    blamed = collections.Counter()
    for found in rust_suspects.values():
        blamed.update({label[0] for label, _, _ in found})

    target = work / "report"
    shutil.rmtree(target, ignore_errors=True)
    (target / "source").mkdir(parents=True)
    file_rows = []
    for path, index in order.items():
        file = files[path]
        weights, ran = total((f[2], f[3]) for f in file["functions"])
        file_rows.append(
            {
                "path": path.removeprefix("crates/"),
                "w": weights,
                "runs": scenarios.counts(ran),
                "blamed": blamed[index],
                "classes": reverse[path],
                "functions": [[n, w, scenarios.counts(r), line] for n, line, w, r in file["functions"]],
            }
        )
        source = json.dumps({"text": file["text"], "lines": file["lines"]}, ensure_ascii=False)
        script = f"source({index}, {source.replace('</', '<\\/')});"
        (target / "source" / f"{index}.js").write_text(script, encoding="utf-8")

    about = lambda path: json.loads(path.read_text(encoding="utf-8")).get("description", "")
    details = {name: about(folder / f"{name}.json") for name, folder in folders.items()}
    commit = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=REPOSITORY, text=True)
    data_report = work / "data-report.json"
    data = {
        "commit": commit.strip(),
        "repeat": repeat,
        "startup": startup,
        "states": STATES,
        "levels": LEVELS,
        "systems": [[name, SYSTEMS[name], weights] for name, weights in systems.items()],
        "classes": class_rows,
        "files": file_rows,
        "scenarios": [
            {
                **result,
                "about": details.get(name, ""),
                "vanilla": vanilla_suspects.get(name, []),
                "puffkin": rust_suspects.get(name, []),
            }
            for name, result in verdicts.items()
            if name != vanilla.IDLE
        ],
        "data": json.loads(data_report.read_text(encoding="utf-8")) if data_report.exists() else None,
        "worldgen": world_generation(areas, traces / "areas"),
    }
    text = json.dumps(data, ensure_ascii=False, separators=(",", ":"))
    (target / "report.json").write_text(text, encoding="utf-8")
    (target / "report.js").write_text(f"const REPORT = {text.replace('</', '<\\/')};", encoding="utf-8")
    (target / "summary.md").write_text(markdown(data), encoding="utf-8")
    shutil.copy(HERE / "report.html", target / "index.html")
    return target / "index.html"
