"""Extract Puffkin's game data from the official jars and compare it with assets/."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

import item_poses

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
VERSION = "26.4.1"
JAR_SHA1 = "20079a472e74225dc17f924ae69eb7710b372f58"
CLIENT_SHA1 = "c51ee711a01fe08367403248f57ab6be85b372ac"
MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
JAVA_MAJOR = 25
JAVA_FOLDERS = (
    "C:/Program Files/Eclipse Adoptium",
    "C:/Program Files/Java",
    "C:/Program Files/Microsoft",
    "/usr/lib/jvm",
    "/opt/java",
    str(Path.home() / ".sdkman/candidates/java"),
)
MAX_DIFFERENCES = 300
NOT_EXTRACTED = {
    "multi_noise_sample_no_blend_no_beard_0_0_0.json": "test fixture, not game data",
}


def sha1(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha1").hexdigest()


def fetch_json(url):
    with urllib.request.urlopen(url, timeout=60) as response:
        return json.load(response)


def download(side, target):
    versions = fetch_json(MANIFEST)["versions"]
    version = next(v for v in versions if v["id"] == VERSION)
    print(f"Downloading the {VERSION} {side}")
    save(fetch_json(version["url"])["downloads"][side]["url"], target)


def save(url, target):
    partial = target.with_suffix(".part")
    with urllib.request.urlopen(url, timeout=60) as response:
        with partial.open("wb") as file:
            shutil.copyfileobj(response, file)
    partial.replace(target)


def official_jar(side, expected, given, work):
    jar = given or work / f"{side}-{VERSION}.jar"
    if not given and not (jar.exists() and sha1(jar) == expected):
        download(side, jar)
    if sha1(jar) != expected:
        sys.exit(f"{jar} is not the official {VERSION} {side}")
    return jar


def unpack(jar, work):
    """Unpack the server and its libraries and return the class path."""
    folder = work / f"unpacked-{JAR_SHA1}"
    if not folder.exists():
        partial = work / "unpacking"
        shutil.rmtree(partial, ignore_errors=True)
        with zipfile.ZipFile(jar) as bundler:
            for name in bundler.namelist():
                parts = name.split("/")
                if parts[:2] in (["META-INF", "versions"], ["META-INF", "libraries"]):
                    bundler.extract(name, partial)
        partial.rename(folder)
    return sorted(folder.rglob("*.jar"))


def java_major(home):
    try:
        lines = (home / "release").read_text(encoding="utf-8").splitlines()
    except OSError:
        return None
    versions = [line for line in lines if line.startswith("JAVA_VERSION=")]
    return int(versions[0].split('"')[1].split(".")[0]) if versions else None


def find_java(given):
    homes = [given] if given else []
    if not given:
        if "JAVA_HOME" in os.environ:
            homes.append(Path(os.environ["JAVA_HOME"]))
        for folder in map(Path, JAVA_FOLDERS):
            if folder.is_dir():
                homes += sorted(folder.iterdir())
    for home in homes:
        compiler = shutil.which("javac", path=home / "bin")
        if compiler and java_major(home) == JAVA_MAJOR:
            return home / "bin"
    sys.exit(f"No JDK {JAVA_MAJOR} found. Pass its folder with --java-home.")


def run_java(command, work, log):
    environment = {k: v for k, v in os.environ.items() if k != "JDK_JAVA_OPTIONS"}
    with log.open("w", encoding="utf-8") as output:
        code = subprocess.call(
            command, cwd=work, env=environment, stdout=output, stderr=output
        )
    if code != 0:
        print(log.read_text(encoding="utf-8", errors="replace")[-4000:])
        sys.exit(f"{Path(command[0]).name} failed. The full output is in {log}")


def extract(arguments):
    """Run the extractor and return the folder with its files."""
    work = arguments.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    java = find_java(arguments.java_home)
    jars = unpack(official_jar("server", JAR_SHA1, arguments.jar, work), work)
    client = official_jar("client", CLIENT_SHA1, arguments.client_jar, work)
    classes = work / "classes"
    out = work / "out"
    for old in out.glob("*.json"):
        old.unlink()
    class_path = os.pathsep.join(path.as_posix() for path in jars)
    sources = sorted(path.as_posix() for path in (HERE / "src").rglob("*.java"))
    # The class path is too long for a command line on Windows
    options = work / "class-path.txt"
    options.write_text(
        f'-cp "{classes.as_posix()}{os.pathsep}{class_path}"', encoding="utf-8"
    )
    compiler = [str(java / "javac"), f"@{options}", "-proc:none", "-nowarn"]
    run_java(
        [*compiler, "-d", str(classes), *sources],
        work,
        work / "javac.log",
    )
    run_java(
        [
            str(java / "java"),
            "-Xmx2G",
            f"@{options}",
            "puffkin.extractor.Main",
            str(out),
        ],
        work,
        work / "extractor.log",
    )
    poses = json.dumps(item_poses.extract(client), separators=(",", ":"))
    (out / "item_poses.json").write_text(poses, encoding="utf-8")
    return out


def by_name(entries, key="name"):
    """Turn a list into a map. The position stays where it is the only id."""
    if all(isinstance(entry, str) for entry in entries):
        return {name: position for position, name in enumerate(entries)}
    names = [entry[key] for entry in entries]
    if len(set(names)) != len(names):
        names = [f"{name}#{entry['id']}" for name, entry in zip(names, entries)]
    return {
        name: entry if "id" in entry else entry | {"position": position}
        for position, (name, entry) in enumerate(zip(names, entries))
    }


def blocks(data, folder):
    """Replace indexes and keys by what they stand for, as their numbers may change."""
    properties = {
        entry["hash_key"]: entry["enum_name"]
        for entry in json.loads((folder / "properties.json").read_text("utf-8"))
    }
    sound_types = {entry["name"]: entry for entry in data["sound_types"]}
    sound_names = [entry["name"] for entry in data["sound_types"]]
    named = {}
    for block in data["blocks"]:
        for entry in [block, *block["states"]]:
            if "sound_type" in entry:
                entry["sound_type"] = sound_names[entry["sound_type"]]
        for state in block["states"]:
            for key, value in state.items():
                if key.endswith("_shapes"):
                    state[key] = [data["shapes"][index] for index in value]
        if "block_entity_type" in block:
            block["block_entity_type"] = data["block_entity_types"][
                block["block_entity_type"]
            ]
        block["properties"] = [properties[key] for key in block["properties"]]
        named[block["name"]] = block
    named["sound_types"] = sound_types
    named["block_entity_types"] = by_name(data["block_entity_types"])
    return named


def properties(data, _folder):
    return by_name(
        [
            {key: value for key, value in entry.items() if key != "hash_key"}
            for entry in data
        ],
        "enum_name",
    )


def entities(data, _folder):
    for entity in data.values():
        if "attributes" in entity:
            entity["attributes"] = {
                name: value
                for attribute in entity["attributes"]
                for name, value in attribute.items()
            }
    return data


def effects(data, _folder):
    for effect in data.values():
        effect["attribute_modifiers"] = {
            modifier["attribute"]: modifier
            for modifier in effect["attribute_modifiers"]
        }
    return data


def villagers(data, _folder):
    for profession in data["professions"].values():
        for key, value in profession.items():
            if isinstance(value, list):
                profession[key] = sorted(value)
    return data


def rpc_schema(data, _folder):
    data["methods"] = by_name(data["methods"])
    return data


NORMALIZE = {
    "blocks.json": blocks,
    "properties.json": properties,
    "entities.json": entities,
    "effect.json": effects,
    "villager_data.json": villagers,
    "json-rpc-api-schema.json": rpc_schema,
}


def load(folder, name):
    data = json.loads((folder / name).read_text(encoding="utf-8"))
    if name in NORMALIZE:
        return NORMALIZE[name](data, folder)
    return by_name(data) if isinstance(data, list) else data


def leaves(value):
    children = value.values() if isinstance(value, dict) else value
    if isinstance(value, (dict, list)) and value:
        return sum(map(leaves, children))
    return 1


def same(ours, vanilla):
    # True == 1 in Python
    return ours == vanilla and isinstance(ours, bool) == isinstance(vanilla, bool)


def compare(path, ours, vanilla, differences):
    """Collect the differences below path and return the number of equal values."""
    if isinstance(ours, dict) and isinstance(vanilla, dict) and (ours or not vanilla):
        equal = 0 if vanilla else 1
        for key in [*vanilla, *(key for key in ours if key not in vanilla)]:
            child = f"{path}.{key}" if path else key
            if key in ours and key in vanilla:
                equal += compare(child, ours[key], vanilla[key], differences)
            else:
                differences.append(
                    {"path": child, "ours": ours.get(key), "vanilla": vanilla.get(key)}
                )
        return equal
    if isinstance(ours, list) and isinstance(vanilla, list) and vanilla:
        if len(ours) == len(vanilla):
            return sum(
                compare(f"{path}[{index}]", *pair, differences)
                for index, pair in enumerate(zip(ours, vanilla))
            )
    elif same(ours, vanilla):
        return 1
    differences.append({"path": path, "ours": ours, "vanilla": vanilla})
    return 0


def compare_file(ours, vanilla):
    differences = []
    equal = 0
    groups_equal = 0
    for name in vanilla:
        if name in ours:
            before = len(differences)
            equal += compare(name, ours[name], vanilla[name], differences)
            groups_equal += len(differences) == before
    return {
        "values": leaves(vanilla),
        "equal": equal,
        "groups": len(vanilla),
        "groups_equal": groups_equal,
        "missing": [name for name in vanilla if name not in ours],
        "extra": [name for name in ours if name not in vanilla],
        "differences": differences[:MAX_DIFFERENCES],
        "differences_total": len(differences),
    }


def check(assets, out):
    files = {}
    not_extracted = {}
    extracted = {path.name for path in out.glob("*.json")}
    committed = {path.name for path in assets.glob("*.json")}
    for name in sorted(extracted | committed):
        if name not in extracted:
            not_extracted[name] = NOT_EXTRACTED.get(name, "unknown to the extractor")
        elif name in committed:
            files[name] = compare_file(load(assets, name), load(out, name))
        else:
            files[name] = compare_file({}, load(out, name))
    return {"minecraft": VERSION, "files": files, "not_extracted": not_extracted}


def print_report(report):
    print(
        f"{'file':36}{'values':>9}{'equal':>9}"
        f"{'missing':>9}{'extra':>7}{'different':>11}"
    )
    for name, file in report["files"].items():
        print(
            f"{name:36}{file['values']:>9}{file['equal']:>9}"
            f"{len(file['missing']):>9}{len(file['extra']):>7}"
            f"{file['differences_total']:>11}"
        )
    for name, reason in report["not_extracted"].items():
        print(f"{name}: not extracted, {reason}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", nargs="?", choices=["check"])
    parser.add_argument("--out", type=Path, help="folder for the extracted files")
    parser.add_argument("--jar", type=Path, help=f"official {VERSION} server jar")
    parser.add_argument(
        "--client-jar", type=Path, help=f"official {VERSION} client jar"
    )
    parser.add_argument("--work", type=Path, default=ROOT / "target/extractor")
    parser.add_argument("--java-home", type=Path, help=f"folder of a JDK {JAVA_MAJOR}")
    parser.add_argument("--assets", type=Path, default=ROOT / "assets")
    parser.add_argument("--report", type=Path, help="JSON report that check writes")
    arguments = parser.parse_args()
    if not arguments.command and not arguments.out:
        parser.error("--out is required")

    extracted = extract(arguments)
    if arguments.command:
        report = check(arguments.assets, extracted)
        print_report(report)
        if arguments.report:
            arguments.report.write_text(json.dumps(report, indent=1) + "\n", "utf-8")
    if arguments.out:
        shutil.copytree(extracted, arguments.out, dirs_exist_ok=True)
        print(f"Wrote {len(list(extracted.iterdir()))} files to {arguments.out}")


if __name__ == "__main__":
    main()
