#!/usr/bin/env python3
"""Runs the same scenarios on several Minecraft servers and writes their numbers as JSON.

servers.md says what is measured and how to run it. ci/testbench.sh does so on the Jenkins node.
"""

import argparse
import json
import os
import re
import resource
import shutil
import signal
import statistics
import subprocess
import sys
import threading
import time
from datetime import date
from itertools import product
from pathlib import Path

SEED = 42
VIEW = 10
HEAP = "-Xmx6G"

# Protocol, console and settings of every server. The rest is its own default.
SERVERS = {
    "vanilla": ("Vanilla", 779, "java"),
    "paper": ("Paper", 779, "java"),
    "folia": ("Folia", 777, "java"),
    "blazefolia": ("BlazeFolia", 777, "java"),
    "pumpkin": ("Pumpkin", 779, "pumpkin"),
    "soulshale": ("Soulshale", 779, "native"),
    "puffkin": ("Puffkin", 779, "pumpkin"),
}
REGIONS = ("folia", "blazefolia")
MINECRAFT = {777: "26.3", 779: "26.4.1"}

PROPERTIES = f"""accepts-transfers=false
allow-flight=true
difficulty=easy
gamemode=creative
level-seed={SEED}
max-players=300
online-mode=false
server-ip=127.0.0.1
server-port={{port}}
simulation-distance={VIEW}
spawn-protection=0
view-distance={VIEW}
white-list=false
"""

PUMPKIN = f"""seed = "{SEED}"
allow_flight = true
spawn_protection = 0
default_difficulty = "Easy"
default_gamemode = "Creative"

[networking.java]
address = "127.0.0.1:{{port}}"
max_players = 300
online_mode = false
encryption = false
view_distance = {VIEW}
simulation_distance = {VIEW}

[networking.java.authentication]
enabled = false

[networking.bedrock]
enabled = false

[networking.bedrock.nethernet]
enabled = false

[commands]
use_tty = false

[logging]
color = false
"""

READY = re.compile(r'For help, type "help"|Server is now running')
VERSION = re.compile(r"(?:Puffkin|minecraft server version) (\d\S+)")
COMMIT = re.compile(r"Commit +([0-9a-f]{7,})")

# The build area. High enough that nothing in it touches the ground.
X, Y, Z = 512, 280, 512
CENTER = (X + 32, Z + 32)
# Entity type ids of the two protocols.
KINDS = {
    777: {"cow": 30, "sheep": 114, "pig": 101, "chicken": 26, "villager": 143, "zombie": 154,
          "skeleton": 118, "creeper": 32, "spider": 127, "slime": 120, "item": 72, "tnt": 136},
    779: {"cow": 30, "sheep": 116, "pig": 103, "chicken": 26, "villager": 145, "zombie": 156,
          "skeleton": 120, "creeper": 32, "spider": 129, "slime": 122, "item": 74, "tnt": 138},
}  # fmt: skip


TICKS = os.sysconf("SC_CLK_TCK")


class Problem(Exception):
    """What a server did not manage. Goes into the results."""


# Scenes


def fill(a, b, block):
    return "fill {} {} {} {} {} {} minecraft:{}".format(*a, *b, block)


def hall(floor, wall, height):
    """96 x 96 blocks with walls around the build area."""
    low, high = (X - 16, Z - 16), (X + 79, Z + 79)
    top = Y + height - 1
    return [
        fill((low[0], Y - 1, low[1]), (high[0], Y - 1, high[1]), floor),
        fill((low[0], Y, low[1]), (high[0], top, low[1]), wall),
        fill((low[0], Y, high[1]), (high[0], top, high[1]), wall),
        fill((low[0], Y, low[1]), (low[0], top, high[1]), wall),
        fill((high[0], Y, low[1]), (high[0], top, high[1]), wall),
    ]


def animals():
    kinds = ("cow", "sheep", "pig", "chicken")
    for i in range(4000):
        x, z = X - 14.5 + i % 64 * 1.45, Z - 14.5 + i // 64 * 1.45
        yield f"summon minecraft:{kinds[i % 4]} {x:.2f} {Y} {z:.2f}"


def farm():
    return [*hall("grass_block", "glass", 2), *animals()]


def far_farm():
    corners = f"{X - 32} {Z - 32} {X + 95} {Z + 95}"
    return [f"forceload add {corners}", *farm()]


def monsters():
    """2,000 monsters in a dark hall. They see villagers behind glass that they cannot reach."""
    # Of 20: 8 zombies, 4 skeletons, 3 creepers, 3 spiders and 2 slimes.
    order = "z s z c z p z s l z c z p s z c l z p s".split()
    names = {"z": "zombie", "s": "skeleton", "c": "creeper", "p": "spider", "l": "slime"}
    yield "difficulty normal"
    yield from hall("stone", "stone", 3)
    yield fill((X - 16, Y + 3, Z - 16), (X + 79, Y + 3, Z + 79), "stone")
    cells = [(X - 4 + 14 * (i % 6), Z - 4 + 14 * (i // 6)) for i in range(36)]
    for x, z in cells:
        yield fill((x - 1, Y, z - 1), (x + 1, Y + 2, z + 1), "glass")
        yield fill((x, Y, z), (x, Y + 1, z), "air")
        yield f"summon minecraft:villager {x}.5 {Y} {z}.5"
    places = [(X - 14 + 2 * (i % 46), Z - 14 + 2 * (i // 46)) for i in range(46 * 46)]
    free = [
        (x, z)
        for x, z in places
        if all(abs(x - a) > 1 or abs(z - b) > 1 for a, b in cells)
    ]
    for i, (x, z) in enumerate(free[:2000]):
        kind = names[order[i % 20]]
        size = ",Size:1" if kind == "slime" else ""
        yield f"summon minecraft:{kind} {x}.5 {Y} {z}.5 {{PersistenceRequired:1b{size}}}"


def village():
    """400 villagers, each with a bed and a job."""
    jobs = (
        "composter lectern smoker barrel loom cartography_table brewing_stand fletching_table "
        "stonecutter grindstone"
    ).split()
    yield from hall("smooth_stone", "glass", 2)
    yield f"setblock {X + 32} {Y} {Z + 32} minecraft:bell"
    for i in range(400):
        x, z = X - 12 + 4 * (i % 20), Z - 12 + 4 * (i // 20)
        bed = "minecraft:white_bed[facing=north,part="
        yield f"setblock {x} {Y} {z} {bed}foot] strict"
        yield f"setblock {x} {Y} {z - 1} {bed}head] strict"
        yield f"setblock {x + 2} {Y} {z} minecraft:{jobs[i % len(jobs)]}"
        yield f"summon minecraft:villager {x + 1}.5 {Y} {z + 1}.5"


def redstone():
    """93 clocks. Each powers 15 redstone dust and a sticky piston."""
    yield fill((X - 1, Y - 1, Z - 1), (X + 64, Y - 1, Z + 64), "smooth_stone")
    clocks = [(X + 2 + 20 * (i % 3), Z + 1 + 2 * (i // 3)) for i in range(93)]
    for x, z in clocks:
        yield fill((x + 2, Y, z), (x + 16, Y, z), "redstone_wire")
        yield f"setblock {x + 17} {Y} {z} minecraft:sticky_piston[facing=up]"
        yield f"setblock {x + 17} {Y + 1} {z} minecraft:stone"
    # Two observers that look at each other start once the second one is there.
    for x, z in clocks:
        yield f"setblock {x} {Y} {z} minecraft:observer[facing=east]"
        yield f"setblock {x + 1} {Y} {z} minecraft:observer[facing=west]"


def items():
    yield fill((X - 1, Y - 1, Z - 1), (X + 64, Y - 1, Z + 64), "smooth_stone")
    stack = '{Item:{id:"minecraft:cobblestone",count:1},PickupDelay:32767s,Age:-32768s}'
    for i in range(2000):
        x, z = X + 1 + i % 50 * 1.25, Z + 1 + i // 50 * 1.25
        yield f"summon minecraft:item {x} {Y} {z} {stack}"


SCENES = {
    "animals": (farm, {"cow": 1000, "sheep": 1000, "pig": 1000, "chicken": 1000}),
    "far_animals": (far_farm, {"cow": 1000, "sheep": 1000, "pig": 1000, "chicken": 1000}),
    "monsters": (monsters, {"zombie": 800, "skeleton": 400, "creeper": 300, "spider": 300}),
    "villagers": (village, {"villager": 400}),
    "redstone": (redstone, {}),
    "items": (items, {"item": 2000}),
}


# Reading the answers


def tick_query(text):
    """The mean and the 95th percentile of the last 100 ticks from `tick query`."""
    mean = re.search(r"Average time per tick: ([\d.]+) ?ms", text)
    slow = re.search(r"P95: ([\d.]+) ?ms", text)
    if not mean or not slow:
        raise Problem(f"no tick times in {text[-300:]!r}")
    return {"mspt": float(mean[1]), "p95": float(slow[1])}


def region_report(text):
    """The slowest region from Folia's `tps`."""
    regions = re.findall(r"at ([\d.,]+) MSPT at ([\d.,]+) TPS", text)
    if not regions:
        raise Problem(f"no regions in {text[-300:]!r}")
    number = lambda value: float(value.replace(",", ""))  # noqa: E731
    return {
        "mspt": max(number(mspt) for mspt, _ in regions),
        "tps": min(number(tps) for _, tps in regions),
    }


def longest_gap(times):
    """The longest time between two game times, without the second that is always between them."""
    gaps = [after[0] - before[0] for before, after in zip(times, times[1:])]
    return max(gaps, default=0)


def ticks_since(moment, times):
    """How far the game got after a moment. A lit TNT waits up to 80 ticks, and a frozen game none."""
    after = [time for at, time in times if moment is not None and at > moment]
    return after[-1] - after[0] if after else 0


def median(values):
    return round(statistics.median(values), 3)


# Processes


def cpu_seconds(cpus):
    """How long these CPUs have been busy since the machine started, with whatever."""
    lines = Path("/proc/stat").read_text().splitlines()
    times = {line.split()[0]: [int(t) for t in line.split()[1:9]] for line in lines[1:] if line.startswith("cpu")}
    # The fourth is idle and the fifth waits for the disk.
    return sum(sum(times[f"cpu{cpu}"]) - sum(times[f"cpu{cpu}"][3:5]) for cpu in cpus) / TICKS


class Bots:
    def __init__(self, options, protocol):
        command = [options.bots, options.port, protocol, VIEW]
        self.process = subprocess.Popen(
            [str(part) for part in command],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        before = time.monotonic()
        clock = self.ask("clock")["clock"]
        # From the bots' clock to ours.
        self.offset = (before + time.monotonic()) / 2 - clock

    def send(self, command):
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()

    def answer(self):
        line = self.process.stdout.readline()
        if not line:
            raise Problem("the bots stopped")
        answer = json.loads(line)
        if "error" in answer:
            raise Problem(answer["error"])
        return answer

    def ask(self, command):
        self.send(command)
        return self.answer()

    def stop(self):
        self.process.kill()
        self.process.wait()


class Server:
    """One server in its own folder, on its own CPUs."""

    def __init__(self, options, engine, folder):
        self.options, self.engine, self.folder = options, engine, folder
        _, self.protocol, self.kind = SERVERS[engine]
        self.process = self.bots = None
        self.log = ""
        # CPU time of the processes that are gone.
        self.used = 0
        self.late = False

    def __enter__(self):
        self.bots = Bots(self.options, self.protocol)
        return self

    def start(self):
        binary = self.options.servers[self.engine]
        java = [self.options.java, HEAP, "-jar", binary, "nogui"]
        command = java if self.kind == "java" else [binary]
        self.log, self.ready = "", threading.Event()
        started = time.monotonic()
        self.process = subprocess.Popen(
            ["taskset", "-c", self.options.cpus, *map(str, command)],
            cwd=self.folder,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
        )
        threading.Thread(target=self.read, args=(self.process,), daemon=True).start()
        return started

    def read(self, process):
        with (self.folder / "console.log").open("a", buffering=1) as file:
            for line in process.stdout:
                file.write(line)
                self.log += line
                if READY.search(line):
                    self.ready.set()
        self.ready.set()

    def alive(self):
        if self.process.poll() is not None:
            raise Problem(f"the server stopped with exit code {self.process.returncode}")

    def wait_ready(self, seconds=180):
        if not self.ready.wait(seconds):
            raise Problem(f"not ready after {seconds} seconds")
        self.alive()

    def run(self, *commands):
        self.alive()
        self.process.stdin.write("".join(command + "\n" for command in commands))
        self.process.stdin.flush()

    def answer(self, command, seconds=60):
        """What the console says until it is quiet again."""
        start = len(self.log)
        self.run(command)
        deadline = time.monotonic() + seconds
        size = start
        while time.monotonic() < deadline:
            time.sleep(0.25)
            if size == len(self.log) > start:
                break
            size = len(self.log)
        self.alive()
        return re.sub(r"\x1b\[[\d;]*m|§.", "", self.log[start:])

    def ticks(self):
        if self.engine in REGIONS:
            return region_report(self.answer("tps server 32"))
        return tick_query(self.answer("tick query"))

    def memory(self):
        """MiB in RAM, with shared files."""
        text = Path(f"/proc/{self.process.pid}/smaps_rollup").read_text()
        return int(re.search(r"^Rss:\s+(\d+)", text, re.M)[1]) / 1024

    def cpu(self):
        """Seconds of CPU time."""
        fields = Path(f"/proc/{self.process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / TICKS

    def stop(self, limit=60):
        self.process.send_signal(signal.SIGTERM)
        try:
            self.wait(limit)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.wait()

    def wait(self, limit=None):
        before = resource.getrusage(resource.RUSAGE_CHILDREN)
        self.process.wait(limit)
        after = resource.getrusage(resource.RUSAGE_CHILDREN)
        self.used += after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime

    def give_up(self):
        """Ends whatever waits for the server, because everything it could wait for is gone."""
        self.late = True
        for process in (self.process, self.bots and self.bots.process):
            if process:
                process.kill()

    def __exit__(self, *_):
        if self.process and self.process.poll() is None:
            self.process.kill()
            self.wait()
        self.bots.stop()


# What Puffcube sets for its servers. The redstone tick rate only exists in this mode.
PUFFKIN = """
[world.redstone]
mode = "optimized"
"""


def make_folder(options, engine, name):
    folder = options.work / name
    shutil.rmtree(folder, ignore_errors=True)
    folder.mkdir(parents=True)
    kind = SERVERS[engine][2]
    if kind == "pumpkin":
        text = PUMPKIN.format(port=options.port)
        (folder / f"{engine}.toml").write_text(text + PUFFKIN if engine == "puffkin" else text)
        return folder
    (folder / "eula.txt").write_text("eula=true\n")
    (folder / "server.properties").write_text(PROPERTIES.format(port=options.port))
    # What the launchers unpack on their very first start.
    for cache in ("cache", "libraries", "versions"):
        source = options.work / f"{engine}-cache" / cache
        if source.is_dir():
            shutil.copytree(source, folder / cache)
    return folder


def prepare(options, engine):
    """Lets the launcher download and unpack, so that this is not part of a measurement."""
    cache = options.work / f"{engine}-cache"
    if SERVERS[engine][2] != "java" or cache.is_dir():
        return
    folder = make_folder(options, engine, f"{engine}-prepare")
    with Server(options, engine, folder) as server:
        server.start()
        server.wait_ready(600)
        server.stop()
    cache.mkdir()
    for name in ("cache", "libraries", "versions"):
        if (folder / name).is_dir():
            shutil.move(folder / name, cache / name)
    shutil.rmtree(folder)


# Scenarios


def startup(server):
    """From starting the program until a player stands in the world, new and once more."""
    result = {}
    for world in ("new", "again"):
        started = server.start()
        server.bots.send("first 600")
        first = server.bots.answer()
        result[f"{world}_seconds"] = round(first["in_world"] + server.bots.offset - started, 3)
        time.sleep(2)
        server.bots.ask("leave")
        server.stop()
    return result


def empty(server):
    """A new world without players, one minute after the server is ready."""
    server.start()
    server.wait_ready()
    time.sleep(50)
    cpu, samples = server.cpu(), []
    for _ in range(10):
        time.sleep(1)
        samples.append(server.memory())
    server.alive()
    return {"mib": round(statistics.median(samples), 1), "cores": round((server.cpu() - cpu) / 10, 4)}


def enter(server):
    """Starts the server and puts one player above the build area."""
    server.start()
    server.wait_ready()
    server.bots.ask("first 600")
    server.run("gamerule spawn_mobs false", "gamerule advance_weather false")
    move(server, [(CENTER[0], Y + 40, CENTER[1])])


def move(server, places, first=0):
    """Teleports players and waits until nobody misses a chunk of their view."""
    server.bots.ask("reset")
    server.run(*(f"tp bot{i:05} {x} {y} {z}" for i, (x, y, z) in enumerate(places, first)))
    while True:
        time.sleep(0.25)
        stats = server.bots.ask("stats")
        if stats["lost"]:
            raise Problem(f"a player got lost: {stats['lost'][0]}")
        if stats["teleports"] >= len(places) and not stats["missing"]:
            return stats
        server.alive()


def join(server, count):
    joined = server.bots.ask(f"join {count} 10")
    if joined["problems"]:
        raise Problem(joined["problems"][0])


def counts(server, stats, which="entities"):
    ids = {str(number): name for name, number in KINDS[server.protocol].items()}
    return {ids[number]: count for number, count in stats["first"][which].items() if number in ids}


def measure(server, warmup, seconds=15):
    """Tick time, tick rate, memory and CPU once the server is warm."""
    if server.options.quick:
        warmup, seconds = 2, 5
    time.sleep(warmup)
    server.bots.ask("reset")
    start, cpu, samples, memory = time.monotonic(), server.cpu(), [], []
    while time.monotonic() - start < seconds:
        time.sleep(5)
        samples.append(server.ticks())
        memory.append(server.memory())
    stats = server.bots.ask("stats")
    wall = time.monotonic() - start
    result = {name: median([sample[name] for sample in samples]) for name in samples[0]}
    result["cores"] = round((server.cpu() - cpu) / wall, 3)
    result["mib"] = round(statistics.median(memory), 1)
    if "tps" not in result:
        result["tps"] = round(min(stats["tps"]["mean"] or 0, 20), 2)
    if stats["lost"]:
        raise Problem(f"a player got lost: {stats['lost'][0]}")
    return result, stats


def scene(name):
    build, expected = SCENES[name]

    def run(server):
        enter(server)
        server.run(*build())
        deadline = time.monotonic() + 60
        while True:
            time.sleep(1)
            server.alive()
            found = counts(server, server.bots.ask("stats"))
            if all(found.get(kind, 0) >= count * 0.98 for kind, count in expected.items()):
                break
            if time.monotonic() > deadline:
                raise Problem(f"only {found} of {expected}")
        if name == "far_animals":
            move(server, [(X + 2032, Y + 40, Z + 32)])
        result, stats = measure(server, 20)
        result["entities"] = sum(counts(server, stats).values())
        if name == "redstone":
            check_redstone(server)
        return result

    return run


def check_redstone(server):
    """A clock that runs moves its piston, and that takes block updates."""
    before = server.bots.ask("stats")["packets"]
    time.sleep(2)
    if server.bots.ask("stats")["packets"] - before < 40:
        raise Problem("the clocks do not run")
    rate = "gamerule puffkin:redstone_tick_rate"
    if server.engine == "puffkin" and not re.search(r"set to 20\b", server.answer(rate)):
        raise Problem("redstone is not optimized, or not as fast as in vanilla")


def players(server):
    """200 players in eight groups that walk around, 1,024 blocks from group to group."""
    server.start()
    server.wait_ready()
    server.bots.ask("first 600")
    groups = [(1024 * (i % 4) + 8, 1024 * (i // 4) + 8) for i in range(8)]
    # One player opens up each place, then the others join in groups.
    join(server, 7)
    move(server, [(x, 200, z) for x, z in groups])
    server.run(
        *(fill((x - 24, 199, z - 24), (x + 24, 199, z + 24), "smooth_stone") for x, z in groups)
    )
    for i, (x, z) in enumerate(groups):
        join(server, 24)
        grid = ((x - 16 + 8 * (j % 5), 200, z - 16 + 8 * (j // 5)) for j in range(25))
        move(server, [place for place in grid if place[::2] != (x, z)], 8 + 24 * i)
    server.bots.ask("walk 6")
    result, stats = measure(server, 30, 20)
    result["online"] = stats["online"]
    result["moves"] = stats["moves"]
    return result


def chunks(server):
    """Eight players teleport to places nobody has seen, 2,048 blocks from each other."""
    server.start()
    server.wait_ready()
    server.bots.ask("first 600")
    join(server, 7)
    time.sleep(10)
    result = {}
    # The first round warms the server up. Both are in the results.
    for name, start in (("warmup", 20_000), ("per_second", 60_000)):
        places = [(start + 2048 * (i % 4), 200, start + 2048 * (i // 4)) for i in range(8)]
        cpu, begin = server.cpu(), time.monotonic()
        stats = move(server, places)
        seconds = stats["last_complete"] + server.bots.offset - begin
        result[name] = round(stats["chunks"] / seconds, 1)
        result["chunks"], result["seconds"] = stats["chunks"], round(seconds, 2)
        result["cores"] = round((server.cpu() - cpu) / (time.monotonic() - begin), 2)
        time.sleep(5)
    return result


def tnt(server):
    """20,000 TNT in one block. One in the middle goes off, then all others."""
    enter(server)
    low = (CENTER[0] - 12, Y - 16, CENTER[1] - 12)
    server.run(fill(low, (low[0] + 24, low[1] + 31, low[2] + 24), "tnt"))
    time.sleep(10)
    server.bots.ask("reset")
    lit = time.monotonic()
    server.run(f"summon minecraft:tnt {CENTER[0]} {Y} {CENTER[1]} {{fuse:0}}")
    while True:
        time.sleep(1)
        stats = server.bots.ask("stats")
        server.alive()
        if stats["lost"]:
            raise Problem(f"the player got lost: {stats['lost'][0]}")
        if ticks_since(stats["first"]["last_explosion"], stats["first"]["times"]) >= 100:
            break
    first = stats["first"]
    return {
        "seconds": round(first["last_explosion"] + server.bots.offset - lit, 2),
        # Explosions more than 64 blocks away are not sent. So this counts the TNT that was lit.
        "lit": counts(server, stats, "appeared").get("tnt", 0),
        "left": counts(server, stats).get("tnt", 0),
        "longest_gap": round(longest_gap(first["times"]), 2),
        "mib": round(server.memory(), 1),
    }


# Each with the seconds it may take. A server that hangs must not hold up the others.
SCENARIOS = {
    "startup": (startup, 120),
    "empty": (empty, 120),
    "players": (players, 240),
    "chunks": (chunks, 240),
    **{name: (scene(name), 150) for name in SCENES},
    "tnt": (tnt, 180),
}


# The whole run


class Quiet:
    """Notices what else runs on the cores of the server, also on their second threads."""

    def __init__(self, options):
        self.cores = [int(cpu) for cpu in options.cpus.split(",")]
        self.cpus = set()
        for cpu in self.cores:
            path = Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list")
            self.cpus |= {int(other) for other in re.split("[,-]", path.read_text().strip())}
        self.limit = options.noise
        # Seconds that all tests together may wait for the machine to be quiet.
        self.patience = 300
        self.start()

    def start(self):
        self.since, self.busy = time.monotonic(), cpu_seconds(self.cpus)

    def noise(self, used=0):
        """The share of the cores that others used since the start."""
        others = cpu_seconds(self.cpus) - self.busy - used
        return round(max(others, 0) / (time.monotonic() - self.since) / len(self.cores), 3)

    def wait(self):
        """Returns once the cores were quiet for five seconds, or all patience is used up."""
        while self.patience > 0:
            self.start()
            time.sleep(5)
            if self.noise() <= self.limit:
                return
            self.patience -= 5


def attempt(options, quiet, engine, name):
    folder = make_folder(options, engine, f"{engine}-{name}")
    server = Server(options, engine, folder)
    scenario, limit = SCENARIOS[name]
    watchdog = threading.Timer(limit, server.give_up)
    quiet.start()
    watchdog.start()
    try:
        with server:
            result = scenario(server)
    except Exception as problem:
        if not server.late and not isinstance(problem, (Problem, OSError, ValueError)):
            raise
        result = {"problem": f"not done after {limit} seconds" if server.late else str(problem)}
    finally:
        watchdog.cancel()
    result["noise"] = quiet.noise(server.used)
    for key, pattern in (("version", VERSION), ("commit", COMMIT)):
        if found := pattern.search(server.log):
            options.versions.setdefault(engine, {})[key] = found[1]
    if not options.keep:
        shutil.rmtree(folder, ignore_errors=True)
    return result


def run(options, quiet, engine, name):
    """The quieter one of two attempts, or the first one if that was quiet enough."""
    results = []
    while len(results) < 2:
        quiet.wait()
        results.append(attempt(options, quiet, engine, name))
        if options.quick or "problem" in results[-1] or results[-1]["noise"] <= quiet.limit:
            break
    return min(results, key=lambda result: result["noise"])


def summary(data, scenarios):
    """The middle of every number, one line for each, to read in the log."""
    engines = list(data["servers"])
    yield " ".join([f"{'':28}", *(f"{SERVERS[engine][0]:>14}" for engine in engines)])
    for name in scenarios:
        runs = [data["servers"][engine]["runs"].get(name, []) for engine in engines]
        for key in dict.fromkeys(key for tests in runs for test in tests for key in test):
            cells = []
            for tests in runs:
                values = [test[key] for test in tests if key in test]
                number = values and key != "problem"
                cells.append(f"{median(values):g}" if number else f"{len(values)}x" if values else "-")
            yield " ".join([f"{name + ' ' + key:28}", *(f"{cell:>14}" for cell in cells)])


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    parser.add_argument("servers", nargs="+", metavar="name=path", help=", ".join(SERVERS))
    parser.add_argument("--bots", required=True, type=Path)
    parser.add_argument("--java", default="java")
    parser.add_argument("--work", type=Path, default=Path("bench-servers"))
    parser.add_argument("--out", type=Path, required=True, help="what it has of other tests stays")

    parser.add_argument("--scenarios", nargs="+", default=list(SCENARIOS), choices=SCENARIOS)
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--minutes", type=float, default=90, help="start no test after that")
    parser.add_argument("--quick", action="store_true", help="only find out whether every test works")
    parser.add_argument("--noise", type=float, default=0.1, help="share of the cores others may use")
    parser.add_argument("--cpus", default="4,5,6,7", help="one for each core of the server")
    parser.add_argument("--bot-cpus", default="8,9,10,11,12,13")
    parser.add_argument("--port", type=int, default=26100)
    parser.add_argument("--keep", action="store_true", help="keep the folders of the servers")
    parser.add_argument("--accept-eula", required=True, action="store_true")
    options = parser.parse_args()
    options.servers = {
        name: Path(path).resolve() for name, path in (item.split("=", 1) for item in options.servers)
    }
    options.versions = {}
    options.bots, options.work = options.bots.resolve(), options.work.resolve()
    unknown = options.servers.keys() - SERVERS.keys()
    if unknown:
        parser.error(f"unknown servers: {', '.join(unknown)}")
    return options


def main():
    options = arguments()
    # Leave no server behind.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    options.work.mkdir(parents=True, exist_ok=True)
    # This program and the players stay away from the server.
    os.sched_setaffinity(0, {int(cpu) for cpu in options.bot_cpus.split(",")})
    end = time.monotonic() + options.minutes * 60
    for engine in options.servers:
        prepare(options, engine)
    quiet = Quiet(options)
    data = json.loads(options.out.read_text()) if options.out.exists() else {"servers": {}}
    data["machine"] = re.search(r"model name\s*: (.+)", Path("/proc/cpuinfo").read_text())[1]
    # Every test once, then every test again. So a run that ends early lacks no test.
    for number, name, engine in product(range(options.rounds), options.scenarios, options.servers):
        if time.monotonic() > end:
            print(f"No more tests after {options.minutes:g} minutes", flush=True)
            break
        entry = data["servers"].setdefault(engine, {"runs": {}})
        if number == 0:
            entry["runs"][name] = []
        runs = entry["runs"].setdefault(name, [])
        # Whoever ran out of time once would only do so again.
        if any("not done" in test.get("problem", "") for test in runs):
            continue
        result = run(options, quiet, engine, name)
        runs.append(result)
        print(json.dumps({"scenario": name, "server": engine, "run": len(runs), **result}), flush=True)
        entry |= {
            "measured": date.today().isoformat(),
            "minecraft": MINECRAFT[SERVERS[engine][1]],
            **options.versions.get(engine, {}),
        }
        options.out.write_text(json.dumps(data, indent=2) + "\n")
    print("\n".join(summary(data, options.scenarios)))


if __name__ == "__main__":
    main()
