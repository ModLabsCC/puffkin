"""Builds the parity report: which of vanilla's code Puffkin matches, by category, class and file.

See the section on the parity report in README.md.
"""

import argparse
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

import report
import soulshale
import vanilla

REPOSITORY = Path(__file__).resolve().parents[2]
WRAPPER = Path(__file__).resolve().parent / "coverage_wrapper.rs"
EXAMPLES = ("scenario_replay", "world_sweep")
EXE = ".exe" if os.name == "nt" else ""
NOWHERE = {**os.environ, "LLVM_PROFILE_FILE": os.devnull}
# World generation, as <kind>:<seed>:<min chunk x>:<min chunk z>:<size>. Small areas far apart
# meet more biomes and structures than one large area.
AREAS = [
    f"{kind}:{seed}:{x}:{z}:4"
    for kind, places in {
        "overworld": [
            (1, 0, 0),
            (1, 120, -340),
            (2, -900, 77),
            (2, 4000, 4000),
            (3, -2, -2),
            (3, 612, 1290),
            (4, -5000, 310),
            (4, 88, -7000),
            (5, 0, 9000),
            (5, -333, -333),
            (6, 1500, -1500),
            (6, -40, 2600),
        ],
        "nether": [(1, 0, 0), (1, 50, -60), (2, -200, 300), (3, 700, 20), (4, -18, -900), (5, 4, 4)],
        "end": [(1, 0, 0), (1, 80, 80), (2, -120, 400), (3, 1000, -70), (4, -2, -2), (5, 300, 300)],
        "amplified": [(1, 0, 0), (2, 500, -800)],
        "large_biomes": [(1, 0, 0), (2, 500, -800)],
        "flat": [(1, 0, 0), (2, 30, 40)],
    }.items()
    for seed, x, z in places
]
# One area for each structure of vanilla, found with `/locate structure`.
STRUCTURE_AREAS = {
    "abandoned_camp_bamboo_jungle": "overworld:7:-58:-127:4",
    "abandoned_camp_birch_forest": "overworld:7:4:-127:4",
    "abandoned_camp_cherry_grove": "overworld:7:-290:667:4",
    "abandoned_camp_dappled_forest": "overworld:7:112:-49:4",
    "abandoned_camp_flower_forest": "overworld:7:-33:267:4",
    "abandoned_camp_forest": "overworld:7:24:39:4",
    "abandoned_camp_meadow": "overworld:7:-95:227:4",
    "abandoned_camp_old_growth_birch_forest": "overworld:7:160:127:4",
    "abandoned_camp_old_growth_pine_taiga": "overworld:7:241:18:4",
    "abandoned_camp_old_growth_spruce_taiga": "overworld:7:84:-19:4",
    "abandoned_camp_pale_garden": "overworld:7:257:211:4",
    "abandoned_camp_savanna": "overworld:7:-53:-70:4",
    "abandoned_camp_snowy_taiga": "overworld:7:39:90:4",
    "abandoned_camp_sparse_jungle": "overworld:7:-202:-135:4",
    "abandoned_camp_swamp": "overworld:7:96:126:4",
    "abandoned_camp_taiga": "overworld:7:-61:88:4",
    "abandoned_camp_windswept_forest": "overworld:7:570:-460:4",
    "abandoned_camp_wooded_badlands": "overworld:7:-134:522:4",
    "ancient_city": "overworld:7:-114:127:8",
    "bastion_remnant": "nether:7:4:9:8",
    "buried_treasure": "overworld:7:21:28:4",
    "desert_pyramid": "overworld:7:-477:-150:4",
    "end_city": "end:7:42:60:8",
    "fortress": "nether:7:-13:-12:4",
    "igloo": "overworld:7:43:75:4",
    "jungle_pyramid": "overworld:7:-92:-141:4",
    "mansion": "overworld:7:193:122:8",
    "mineshaft": "overworld:7:12:28:4",
    "mineshaft_mesa": "overworld:7:-111:-95:4",
    "monument": "overworld:7:-21:9:4",
    "nether_fossil": "nether:7:0:0:4",
    "ocean_ruin_cold": "overworld:7:-21:4:4",
    "ocean_ruin_warm": "overworld:7:-39:-31:4",
    "pillager_outpost": "overworld:7:95:-87:4",
    "ruined_portal": "overworld:7:-42:-35:4",
    "ruined_portal_desert": "overworld:7:-77:-74:4",
    "ruined_portal_jungle": "overworld:7:-71:-107:4",
    "ruined_portal_mountain": "overworld:7:-120:-116:4",
    "ruined_portal_nether": "nether:7:22:2:4",
    "ruined_portal_ocean": "overworld:7:22:2:4",
    "ruined_portal_swamp": "overworld:7:-67:-37:4",
    "shipwreck": "overworld:7:-8:17:4",
    "shipwreck_beached": "overworld:7:17:30:4",
    "stronghold": "overworld:7:-91:71:8",
    "swamp_hut": "overworld:7:21:101:4",
    "trail_ruins": "overworld:7:-46:82:4",
    "trial_chambers": "overworld:7:1:14:8",
    "village_desert": "overworld:7:-93:-63:8",
    "village_plains": "overworld:7:54:-18:8",
    "village_savanna": "overworld:7:-38:-48:8",
    "village_snowy": "overworld:7:46:34:8",
    "village_taiga": "overworld:7:67:-71:8",
}
# One area for each biome that the areas above lack, found with `/locate biome`.
BIOME_AREAS = {
    "deep_frozen_ocean": "overworld:7:20:72:4",
    "deep_lukewarm_ocean": "overworld:7:-35:-13:4",
    "eroded_badlands": "overworld:7:-117:-101:4",
    "frozen_ocean": "overworld:8:-28:-58:4",
    "frozen_peaks": "overworld:8:-16:37:4",
    "ice_spikes": "overworld:7:-207:156:4",
    "jagged_peaks": "overworld:8:-60:35:4",
    "mushroom_fields": "overworld:7:226:-187:4",
    "savanna_plateau": "overworld:7:-43:218:4",
    "snowy_beach": "overworld:8:-30:-54:4",
    "snowy_slopes": "overworld:7:-101:134:4",
    "stony_peaks": "overworld:8:-12:79:4",
    "stony_shore": "overworld:8:-22:19:4",
    "sunflower_plains": "overworld:8:87:-130:4",
    "warm_ocean": "overworld:7:-93:-73:4",
    "windswept_gravelly_hills": "overworld:8:-168:-164:4",
    "windswept_hills": "overworld:8:83:37:4",
    "windswept_savanna": "overworld:7:-55:-19:4",
}
# Superflat worlds with the settings of a preset, and normal worlds with a single biome.
CUSTOM_AREAS = [
    "flat:1:15:8:8",
    "flat:1:-21:-110:8",
    "flat_bottomless_pit:1:13:6:8",
    "flat_classic_flat:1:0:0:4",
    "flat_desert:1:13:6:8",
    "flat_overworld:1:3:18:8",
    "flat_overworld:1:17:17:4",
    "flat_redstone_ready:1:0:0:4",
    "flat_snowy_kingdom:1:13:6:8",
    "flat_snowy_kingdom:1:-1:9:4",
    "flat_the_void:1:-2:-2:4",
    "flat_tunnelers_dream:1:-3:-45:8",
    "flat_water_world:1:13:-25:8",
    "flat_water_world:1:3:8:4",
    "biome_plains:1:-12:-120:8",
    "biome_desert:1:13:6:8",
    "biome_lush_caves:1:0:0:4",
]
# More structures that put random rooms together, for the rooms that the areas above lack.
ROOM_AREAS = [
    "biome_dark_forest:1:42:1:8",
    "biome_dark_forest:2:8:33:8",
    "biome_dark_forest:3:18:31:8",
    "biome_dark_forest:4:45:33:8",
    "biome_deep_ocean:1:10:21:4",
    "biome_deep_ocean:2:18:8:4",
    "biome_deep_ocean:4:15:-1:4",
    "nether:1:-17:31:8",
]
AREAS += [*STRUCTURE_AREAS.values(), *BIOME_AREAS.values(), *CUSTOM_AREAS, *ROOM_AREAS]


def log(text):
    print(f"[{time.strftime('%H:%M:%S')}] {text}", flush=True)


RAN = re.compile(r"^(\S+)\n# Func Hash:\n\d+\n# Num Counters:\n\d+\n# Counter Values:\n((?:\d+\n)+)", re.MULTILINE)


def functions_of(job):
    tool, profile = job
    command = [tool, "merge", "-sparse", "-text", profile, "-o", "-"]
    text = subprocess.run(command, check=True, capture_output=True, text=True).stdout
    return profile.stem, {name for name, counts in RAN.findall(text) if counts.strip("0\n")}


class Puffkin:
    """The examples of the server, built so that they say which code ran."""

    def __init__(self, target, jobs):
        self.target, self.jobs = target, jobs
        libraries = subprocess.check_output(["rustc", "--print", "target-libdir"], text=True).strip()
        self.tools = Path(libraries).parent / "bin"
        if not (self.tools / f"llvm-cov{EXE}").exists():
            raise SystemExit("run `rustup component add llvm-tools` first")

    def build(self):
        self.target.mkdir(parents=True, exist_ok=True)
        wrapper = self.target / f"coverage_wrapper{EXE}"
        subprocess.run(["rustc", "--edition", "2024", "-O", WRAPPER, "-o", wrapper], check=True)
        env = {
            **os.environ,
            "CARGO_TARGET_DIR": str(self.target),
            "RUSTC_WORKSPACE_WRAPPER": str(wrapper),
        }
        names = [value for name in EXAMPLES for value in ("--example", name)]
        command = ["cargo", "build", "--locked", "-p", "puffkin-content", *names]
        subprocess.run(command, cwd=REPOSITORY, env=env, check=True)

    def example(self, name):
        return self.target / "debug/examples" / f"{name}{EXE}"

    def llvm(self, tool, *args, **options):
        command = [str(self.tools / f"{tool}{EXE}"), *map(str, args)]
        return subprocess.run(command, check=True, **options)

    def profiled(self, folder, name, action):
        """Runs `action` with an environment that keeps the profile of its process."""
        folder.mkdir(parents=True, exist_ok=True)
        raw, kept = folder / f"{name}.profraw", folder / f"{name}.profdata"
        kept.unlink(missing_ok=True)
        action({**os.environ, "LLVM_PROFILE_FILE": str(raw)})
        # A process that crashed or was stopped writes none, or a broken one.
        if raw.exists():
            try:
                self.llvm("llvm-profdata", "merge", "-sparse", raw, "-o", kept, capture_output=True)
            except subprocess.CalledProcessError:
                kept.unlink(missing_ok=True)
            raw.unlink()

    def replay(self, folders, out, limit, profiles=None):
        """Replays `{name: folder of its file}`."""
        out.mkdir(parents=True, exist_ok=True)
        binary = self.example("scenario_replay")

        def one(name):
            replay = lambda env: soulshale.replay(binary, folders[name], out, name, limit, env)
            if profiles:
                self.profiled(profiles, name, replay)
            else:
                replay(NOWHERE)

        with concurrent.futures.ThreadPoolExecutor(self.jobs) as pool:
            list(pool.map(one, folders))

    def sweep(self, recorded, areas, out, limit, profiles):
        out.mkdir(parents=True, exist_ok=True)

        def one(area):
            name = vanilla.area_name(area)
            target = out / f"{name}.json"
            target.unlink(missing_ok=True)
            recording = recorded / f"{area.replace(':', '_')}.bin.gz"
            command = [str(self.example("world_sweep")), str(recording), str(target)]

            def run(env):
                quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.PIPE}
                try:
                    done = subprocess.run(command, **quiet, timeout=limit, env=env)
                    error = done.stderr.decode(errors="replace").strip()[-300:]
                except subprocess.TimeoutExpired:
                    error = "timeout"
                if not target.exists():
                    target.write_text(json.dumps({"error": error or "crashed"}), encoding="utf-8")

            self.profiled(profiles, name, run)

        with concurrent.futures.ThreadPoolExecutor(self.jobs) as pool:
            list(pool.map(one, areas))

    def functions(self, profiles):
        """The mangled names of the functions that each profile ran."""
        tool = self.tools / f"llvm-profdata{EXE}"
        jobs = [(tool, path) for path in sorted(profiles.glob("*.profdata"))]
        with concurrent.futures.ProcessPoolExecutor(self.jobs) as pool:
            return dict(pool.map(functions_of, jobs, chunksize=4))

    def lines(self, profiles, names, work):
        """`{file: {"lines": {line: ran}, "functions": {line: [names]}}}` over the named runs."""
        chosen = [profiles / f"{name}.profdata" for name in names]
        chosen = [path for path in chosen if path.exists()]
        if not chosen:
            return {}
        listing = work.with_suffix(".txt")
        listing.write_text("\n".join(map(str, chosen)), encoding="utf-8")
        merged = work.with_suffix(".profdata")
        self.llvm("llvm-profdata", "merge", "-sparse", "-f", listing, "-o", merged)
        binaries = [self.example(EXAMPLES[0]), *(v for name in EXAMPLES[1:] for v in ("-object", self.example(name)))]
        exported = self.llvm("llvm-cov", "export", "-format=lcov", f"-instr-profile={merged}", *binaries, capture_output=True)
        files, current = {}, None
        for line in exported.stdout.decode(errors="replace").splitlines():
            kind, _, value = line.partition(":")
            if kind == "SF":
                path = Path(value)
                inside = path.is_relative_to(REPOSITORY / "crates")
                name = path.relative_to(REPOSITORY).as_posix() if inside else None
                current = files.setdefault(name, {"lines": {}, "functions": {}}) if inside else None
            elif current is None:
                continue
            elif kind == "DA":
                number, count = value.split(",")[:2]
                number, ran = int(number), count != "0"
                current["lines"][number] = current["lines"].get(number, False) or ran
            elif kind == "FN":
                number, name = value.split(",", 1)
                current["functions"].setdefault(int(number), []).append(name)
        return files


def check_data(work, java_home, jar):
    """Compares `assets` with the game data that vanilla's server has."""
    target = work / "data-report.json"
    command = [sys.executable, REPOSITORY / "tools/extractor/extract.py", "check"]
    command += ["--assets", REPOSITORY / "assets", "--report", target, "--work", work / "extractor"]
    command += ["--java-home", java_home, *(["--jar", jar] if jar else [])]
    subprocess.run(list(map(str, command)), check=False)
    return json.loads(target.read_text(encoding="utf-8"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--soulshale", type=Path, required=True, help="Soulshale checkout")
    parser.add_argument("--work", type=Path, default=REPOSITORY / "target/parity", help="folder for everything")
    parser.add_argument("--java-home", type=Path, default=os.environ.get("JAVA_HOME"), help="JDK 25")
    parser.add_argument("--jar", type=Path, help="Mojang's server, downloaded without it")
    parser.add_argument("--accept-eula", action="store_true", help="https://aka.ms/MinecraftEULA")
    parser.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    parser.add_argument("--recorders", type=int, default=4, help="vanilla servers at once, 3 GB each")
    parser.add_argument("--repeat", type=int, default=3, help="replays that tell random differences apart")
    parser.add_argument("--limit", type=int, default=300, help="seconds per scenario")
    parser.add_argument("--report-only", action="store_true", help="use the results of the last run")
    args = parser.parse_args()
    if not args.accept_eula:
        raise SystemExit("recording runs Mojang's server: pass --accept-eula if you accept its EULA")
    if not args.java_home:
        raise SystemExit("--java-home or JAVA_HOME has to name a JDK 25")
    work = args.work.resolve()
    traces, profiles = work / "traces", work / "profiles"
    puffkin = Puffkin(work / "target", args.jobs)
    covered = work / "vanilla-coverage.json"
    if not args.report_only:
        log(f"vanilla: scenarios and {len(AREAS)} generated areas, only what is not recorded yet")
        covered = vanilla.coverage(args.soulshale, work, args.java_home, args.jar, args.recorders, AREAS)
    folders = {path.stem: path.parent for path in vanilla.scenario_files(args.soulshale, work)}
    folders[vanilla.IDLE] = work
    if not args.report_only:
        log("data: comparing assets with vanilla's server")
        check_data(work, args.java_home, args.jar)
        log("puffkin: building")
        puffkin.build()
        for folder in (traces, profiles):
            shutil.rmtree(folder, ignore_errors=True)
        for i in range(args.repeat):
            log(f"puffkin: replay {i + 1} of {args.repeat}")
            keep = None if i else profiles
            puffkin.replay(folders, traces / str(i), args.limit, keep)
        log("puffkin: generating the areas")
        puffkin.sweep(work / "areas", AREAS, traces / "areas", args.limit * 4, profiles)
    log("report")
    target = report.build(work, puffkin, covered, folders, [vanilla.area_name(a) for a in AREAS], args.repeat)
    log(f"open {target}")


if __name__ == "__main__":
    sys.exit(main())
