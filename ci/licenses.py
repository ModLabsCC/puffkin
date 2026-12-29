"""Writes the licenses of everything from others in the Linux program, which `puffkin --licenses` shows.

It fails if a library has no license text, so that no new one gets in without it.

    python3 ci/licenses.py licenses.gz
    PUFFKIN_LICENSES="$PWD/licenses.gz" cargo build --release -p puffkin
"""

import gzip
import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-gnu"
LICENSE = re.compile(r"(?i)(un)?(licen[cs]e|copying)([-_. ].*)?")
NOTICE = re.compile(r"(?i)(copyright|notice|authors|patents)([-_. ].*)?")
CODE = {".c", ".go", ".h", ".json", ".py", ".rs"}
LINE = "\n" + "=" * 80 + "\n"


def run(*command):
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def shipped(metadata):
    """The packages in the program. Macros and build scripts only run while it is built."""
    packages = {package["id"]: package for package in metadata["packages"]}
    needs = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    found = {}
    left = [id for id, package in packages.items() if package["name"] == "puffkin"]
    while left:
        id = left.pop()
        if id in found or any("proc-macro" in target["kind"] for target in packages[id]["targets"]):
            continue
        found[id] = packages[id]
        left += [dep["pkg"] for dep in needs[id] if any(kind["kind"] is None for kind in dep["dep_kinds"])]
    return sorted(found.values(), key=lambda package: (package["name"], package["version"]))


def texts(package, standard):
    """The license files of a library and of the code inside of it, or the standard text of its license."""
    folder = Path(package["manifest_path"]).parent
    files = sorted(folder.rglob("*"))
    if package["source"].startswith("git+"):
        files += sorted(next(parent for parent in folder.parents if (parent / ".git").exists()).iterdir())
    files = [file for file in files if file.suffix.lower() not in CODE and file.is_file()]
    found = [file for file in files if LICENSE.fullmatch(file.name)]
    if not found:
        license = package["license"] or ""
        if "Apache-2.0" not in license or "AND" in license:
            raise ValueError(f"{package['name']} {package['version']} ({license}) has no license text")
        found = [standard / "Apache-2.0.txt"]
        if "LLVM-exception" in license:
            found.append(standard / "LLVM-exception.txt")
    found += [file for file in files if NOTICE.fullmatch(file.name)]
    return [file.read_text(encoding="utf-8", errors="replace") for file in found]


def origin(package):
    """Where the source code of a library is. Some licenses want us to say so."""
    if package["source"].startswith("git+"):
        repository, _, commit = package["source"].removeprefix("git+").partition("#")
        return f"{repository.partition('?')[0]}/tree/{commit}"
    return f"https://crates.io/crates/{package['name']}/{package['version']}"


def write(entries):
    """Many libraries have the same text, so each one is only there once."""
    users = {}
    for name, text in entries:
        _, names = users.setdefault(" ".join(text.split()), (text.strip(), []))
        if name not in names:
            names.append(name)
    return LINE.join(f"{', '.join(names)}\n\n{text}\n" for text, names in users.values())


def main(output):
    metadata = json.loads(run("cargo", "metadata", "--locked", "--format-version=1", f"--filter-platform={TARGET}"))
    rust = Path(run("rustc", "--print=sysroot").strip()) / "share/doc/rust"
    libraries = [package for package in shipped(metadata) if package["source"]]
    names = [f"{package['name']} {package['version']}" for package in libraries]

    # The licenses of the plugin API are its own. The others here are of code and data we took over.
    own = {"LICENSE-APACHE", "LICENSE-MIT"}
    places = ("crates/*/LICENSE-*", "assets/*/LICENSE-*", "assets/NOTICE.md", "assets/*/NOTICE.md")
    files = [file for place in places for file in sorted(ROOT.glob(place)) if file.name not in own]
    entries = [(file.relative_to(ROOT).as_posix(), file.read_text(encoding="utf-8")) for file in files]
    entries += [(name, text) for name, package in zip(names, libraries) for text in texts(package, rust / "licenses")]
    page = re.sub(r"<[^>]+>", "", (rust / "COPYRIGHT-library.html").read_text(encoding="utf-8"))
    entries.append(("Rust's standard library", re.sub(r"\s*\n\s*\n\s*", "\n\n", html.unescape(page))))

    listed = "\n".join(f"{name}, {package['license']}, {origin(package)}" for name, package in zip(names, libraries))
    text = f"Libraries in this program, and where their source code is:\n\n{listed}\n{LINE}{write(entries)}"
    Path(output).write_bytes(gzip.compress(text.encode(), mtime=0))
    print(f"The licenses of {len(libraries)} libraries")


if __name__ == "__main__":
    main(sys.argv[1])
