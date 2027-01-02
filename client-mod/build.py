"""Compile the Fabric mod to puffkin-blocks.jar. The same sources always give the same file."""

import argparse
import os
import sys
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
sys.path.insert(0, str(ROOT / "tools/extractor"))

import extract  # noqa: E402

# The mod loader and its hooks into the game's code, with their SHA-1
FABRIC = "https://maven.fabricmc.net/net/fabricmc"
LIBRARIES = {
    "fabric-loader/0.20.1/fabric-loader-0.20.1.jar": "7c7f9831e9f27b303d5d08decb5f4258a9f03296",
    "sponge-mixin/0.17.5+mixin.0.8.7/sponge-mixin-0.17.5+mixin.0.8.7.jar": "0cef8519a91129d0c21fa03bb9378f0e8ca810e5",
}
JAR = HERE / "puffkin-blocks.jar"
DATE = (2020, 1, 1, 0, 0, 0)


def libraries():
    versions = extract.fetch_json(extract.MANIFEST)["versions"]
    version = next(v for v in versions if v["id"] == extract.VERSION)
    for library in extract.fetch_json(version["url"])["libraries"]:
        if "natives-" not in library["name"]:
            file = library["downloads"]["artifact"]
            yield file["url"], file["sha1"]
    for path, expected in LIBRARIES.items():
        yield f"{FABRIC}/{path}", expected


def fetch(url, expected, folder):
    file = folder / url.rsplit("/", 1)[1]
    if not (file.exists() and extract.sha1(file) == expected):
        extract.save(url, file)
    if extract.sha1(file) != expected:
        sys.exit(f"{url} is not the file that it should be")
    return file


def pack(folders):
    files = {"LICENSE_puffkin-blocks": (ROOT / "LICENSE").read_bytes()}
    for folder in folders:
        for file in folder.rglob("*"):
            if file.is_file():
                files[file.relative_to(folder).as_posix()] = file.read_bytes()
    # Without compression, because not every zlib gives the same bytes
    with zipfile.ZipFile(JAR, "w", zipfile.ZIP_STORED) as jar:
        for name, content in sorted(files.items()):
            entry = zipfile.ZipInfo(name, DATE)
            entry.create_system = 3
            entry.external_attr = 0o644 << 16
            jar.writestr(entry, content)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--client-jar", type=Path)
    parser.add_argument("--java-home", type=Path)
    parser.add_argument("--work", type=Path, default=ROOT / "target/client-mod")
    arguments = parser.parse_args()
    work = arguments.work.resolve()
    folder = work / "libraries"
    folder.mkdir(parents=True, exist_ok=True)
    java = extract.find_java(arguments.java_home)
    client = extract.official_jar(
        "client", extract.CLIENT_SHA1, arguments.client_jar, work
    )
    class_path = [client, *(fetch(*library, folder) for library in libraries())]

    classes = work / "classes"
    for old in classes.rglob("*.class"):
        old.unlink()
    # The class path is too long for a command line on Windows
    options = work / "class-path.txt"
    joined = os.pathsep.join(path.as_posix() for path in class_path)
    options.write_text(f'-cp "{joined}"', encoding="utf-8")
    sources = sorted(path.as_posix() for path in (HERE / "src").rglob("*.java"))
    compiler = [str(java / "javac"), f"@{options}", "-proc:none", "-nowarn"]
    extract.run_java(
        [*compiler, "-d", str(classes), *sources], work, work / "javac.log"
    )
    pack([classes, HERE / "resources"])
    print(f"Wrote {JAR}")


if __name__ == "__main__":
    main()
