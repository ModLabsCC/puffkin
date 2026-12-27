"""Runs Soulshale's scenario recorder on Mojang's server and measures which code each scenario runs.

See the section on the parity report in README.md.
"""

import concurrent.futures
import hashlib
import json
import os
import queue
import shutil
import subprocess
import threading
import urllib.request
import zipfile
from pathlib import Path

import generate
import soulshale
from situations import SITUATIONS

SERVER_SHA1 = "20079a472e74225dc17f924ae69eb7710b372f58"
SERVER_URL = f"https://piston-data.mojang.com/v1/objects/{SERVER_SHA1}/server.jar"
MAVEN = "https://repo1.maven.org/maven2/org/jacoco/"
JACOCO_AGENT = (
    "org.jacoco.agent/0.8.16/org.jacoco.agent-0.8.16-runtime.jar",
    "4325ec32eef129534b61041814d25ec88e3023ce",
)
JACOCO_CLI = (
    "org.jacoco.cli/0.8.16/org.jacoco.cli-0.8.16-nodeps.jar",
    "00718402b9bf534b3c8dceb66408b3c568907e64",
)
PACKAGE = "dev/soulshale/extractor/golden"
OWN_SOURCES = Path(__file__).resolve().parent / "vanilla"
# A server without players or entities. What it runs is startup, not behaviour.
IDLE = "idle"
IDLE_SCENARIO = {"region": [[0, -60, 0], [1, -59, 1]], "ticks": 2, "dimensions": True}
# Seconds a scenario may take before its recorder is stopped.
STALL = 600


def fetch(url, sha1, target):
    if not (target.exists() and hashlib.sha1(target.read_bytes()).hexdigest() == sha1):
        target.parent.mkdir(parents=True, exist_ok=True)
        with urllib.request.urlopen(url) as response:
            data = response.read()
        if hashlib.sha1(data).hexdigest() != sha1:
            raise SystemExit(f"{url} does not have the expected SHA-1")
        target.write_bytes(data)
    return target


def java_environment():
    return {key: value for key, value in os.environ.items() if key != "JDK_JAVA_OPTIONS"}


class Vanilla:
    """Mojang's server with Soulshale's recorder compiled against it."""

    def __init__(self, root, work, java_home, jar):
        self.root, self.work = root, work
        self.bin = java_home / "bin"
        self.agent = fetch(MAVEN + JACOCO_AGENT[0], JACOCO_AGENT[1], work / "jacoco/agent.jar")
        self.cli = fetch(MAVEN + JACOCO_CLI[0], JACOCO_CLI[1], work / "jacoco/cli.jar")
        if jar and hashlib.sha1(jar.read_bytes()).hexdigest() != SERVER_SHA1:
            raise SystemExit(f"{jar} is not the server this report is made for")
        bundler = jar or fetch(SERVER_URL, SERVER_SHA1, work / "server.jar")
        self.jars = []
        with zipfile.ZipFile(bundler) as bundle:
            for name in bundle.namelist():
                if name.startswith(("META-INF/versions/", "META-INF/libraries/")) and name.endswith(".jar"):
                    target = work / "jars" / Path(name).name
                    if not target.exists():
                        target.parent.mkdir(exist_ok=True)
                        target.write_bytes(bundle.read(name))
                    self.jars.append(target)
                    if "/versions/" in name:
                        self.server = target
        self.compile()

    def run(self, tool, *args):
        command = [str(self.bin / tool), *map(str, args)]
        done = subprocess.run(command, capture_output=True, text=True, env=java_environment())
        if done.returncode:
            raise SystemExit(f"{tool} failed:\n{done.stdout[-4000:]}{done.stderr[-4000:]}")

    def compile(self):
        classes = self.work / "classes"
        shutil.rmtree(classes, ignore_errors=True)
        classes.mkdir()
        self.classpath = os.pathsep.join(map(str, [classes, *self.jars, self.agent, self.cli]))
        sources = [*(self.root / "tools/extractor/src").rglob("*.java"), *OWN_SOURCES.glob("*.java")]
        self.run("javac", "-nowarn", "-encoding", "UTF-8", "-d", classes, "-cp", self.classpath, *sources)
        manifest = self.work / "agent.mf"
        manifest.write_text(f"Premain-Class: {PACKAGE.replace('/', '.')}.ParityAgent\n")
        self.hooks = self.work / "agent.jar"
        parts = [f"{PACKAGE}/{path.name}" for path in (classes / PACKAGE).glob("ParityAgent*.class")]
        arguments = [value for part in parts for value in ("-C", classes, part)]
        self.run("jar", "--create", "--file", self.hooks, "--manifest", manifest, *arguments)

    def recorder(self, log):
        # JaCoCo comes first: it has to see the classes before the recorder's agent changes them.
        command = [
            self.bin / "java",
            f"-javaagent:{self.agent}=output=none,includes=net.minecraft.*",
            f"-javaagent:{self.hooks}",
            "-Xmx3g",
            "-cp",
            self.classpath,
            f"{PACKAGE.replace('/', '.')}.CoverageRecorder",
        ]
        return subprocess.Popen(
            list(map(str, command)),
            cwd=self.work,
            env=java_environment(),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            text=True,
            encoding="utf-8",
        )

    def record(self, tasks, out, jobs):
        """Records what has no coverage yet, `{name: (source, target)}`, and returns what failed."""
        out.mkdir(parents=True, exist_ok=True)
        waiting, failed = queue.Queue(), {}
        for name, paths in tasks.items():
            if not (out / f"{name}.exec").exists():
                waiting.put((name, paths))

        def answer(process):
            timer = threading.Timer(STALL, process.kill)
            timer.start()
            try:
                for line in process.stdout:
                    if line.startswith(("@@done", "@@failed")):
                        return line.strip()
                return "@@failed the recorder died"
            finally:
                timer.cancel()

        def worker(index):
            process = None
            with open(out / f"recorder-{index}.log", "w", encoding="utf-8") as log:
                while True:
                    try:
                        name, paths = waiting.get_nowait()
                    except queue.Empty:
                        break
                    if process is None or process.poll() is not None:
                        process = self.recorder(log)
                    line = "\t".join(map(str, [*paths, out / f"{name}.exec"]))
                    process.stdin.write(line + "\n")
                    process.stdin.flush()
                    said = answer(process)
                    if said != "@@done":
                        failed[name] = said.removeprefix("@@failed ")
                        process.kill()
                        process.wait()
                if process:
                    process.stdin.close()
                    process.wait()

        with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
            list(pool.map(worker, range(jobs)))
        return failed

    def write_scenarios(self, folder, recorded):
        """Writes our scenarios and data packs. generate.py needs lists of what the game has."""
        shutil.copytree(Path(__file__).with_name("datapacks"), self.work / "datapacks", dirs_exist_ok=True)
        lists, commands = self.work / "lists.json", self.work / "commands/reports/commands.json"
        if not lists.exists():
            self.run("java", "-cp", self.classpath, "GameLists", lists)
        if not commands.exists():
            self.run(
                "java",
                "-cp",
                self.classpath,
                "net.minecraft.data.Main",
                "--reports",
                "--output",
                self.work / "commands",
            )
        read = lambda path: json.loads(path.read_text(encoding="utf-8"))
        generate.write(self.server, read(lists), read(commands), SITUATIONS, folder, recorded)

    def read(self, recorded, target):
        self.run("java", "-Xmx8g", "-cp", self.classpath, "CoverageReader", self.server, recorded, target)


def scenario_files(root, work):
    """Every scenario vanilla itself is the reference for: Soulshale's and ours."""
    files = sorted((work / "scenarios").glob("*.json"))
    for path in sorted((soulshale.suite(root) / "scenarios").glob("*.json")):
        if json.loads(path.read_text(encoding="utf-8")).get("profile", "vanilla") == "vanilla":
            files.append(path)
    return files


def area_name(area):
    """The name of a generated area, which is `<kind>:<seed>:<min chunk x>:<min chunk z>:<size>`."""
    return "worldgen_" + area.replace(":", "_")


def coverage(root, work, java_home, jar, jobs, areas):
    """Records everything on vanilla and returns the file that says which lines each part ran."""
    vanilla = Vanilla(root, work, java_home, jar)
    out = work / "recorded"
    (work / "areas").mkdir(parents=True, exist_ok=True)
    idle = work / f"{IDLE}.json"
    idle.write_text(json.dumps(IDLE_SCENARIO), encoding="utf-8")
    vanilla.write_scenarios(work / "scenarios", out)
    tasks = {path.stem: (path, out / path.name) for path in [idle, *scenario_files(root, work)]}
    print(
        f"{len(tasks)} scenarios, {sum((out / f'{name}.exec').exists() for name in tasks)} already recorded", flush=True
    )
    failed = vanilla.record(tasks, out, jobs)
    # Generating a world changes static state of the recorder, so no scenario runs after it.
    failed |= vanilla.record({area_name(area): (area, work / "areas") for area in areas}, out, jobs)
    for name, reason in failed.items():
        print(f"vanilla could not record {name}: {reason[:300]}")
    target = work / "vanilla-coverage.json"
    vanilla.read(out, target)
    return target
