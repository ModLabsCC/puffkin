"""Turns a build of main into a release on GitHub. The Jenkinsfile says when.

    release.py next      prints the version this commit gets, or nothing if the program is still the same
    release.py keep      takes the program of the last release, for a commit that gets no version
    release.py publish   signs what ci/release.sh has built and publishes it. Needs GITHUB_TOKEN
"""

import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REPOSITORY = "ModLabsCC/puffkin"
PAGE = f"https://github.com/{REPOSITORY}"
OUT = ROOT / "target/jenkins"
PROGRAM = "puffkin-X64-Linux"
ARCHIVE = f"{PROGRAM}.tar.gz"
MOD = ROOT / "client-mod/puffkin-blocks.jar"
# On the build node. The build itself runs in a container that sees neither of them.
KEY = Path.home() / ".puffkin/release.key"
LAST = Path.home() / ".cache/puffkin-release/last"
# What ends up in the program, and the mod.
SOURCES = ["crates", "assets", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "ci/release.sh", "client-mod",
           ":!assets/tests", ":!*.md"]
UPLOAD_TRIES = 4
UPLOAD_PAUSE = 15  # seconds
GROUPS = {"feat": "New", "perf": "Faster", "fix": "Fixed"}


def git(*command):
    return subprocess.run(["git", *command], cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def number(version):
    return tuple(map(int, version.split(".")))


def releases():
    """The version of every release and its commit."""
    found = {}
    for line in git("ls-remote", "origin", "refs/tags/v*").splitlines():
        commit, name = line.split("\t")
        # An annotated tag has a second line with its commit, which comes after the first one.
        version = re.fullmatch(r"refs/tags/v(\d+\.\d+\.\d+)(\^\{\})?", name)
        if version:
            found[version[1]] = commit
    return found


def changes(since):
    """What was merged since a commit, newest first: pull request titles, or subjects of single commits."""
    for entry in git("log", "--first-parent", "--format=%s%n%b%x00", f"{since}..HEAD").split("\0")[:-1]:
        subject, _, body = entry.strip().partition("\n")
        merged = re.match(r"Merge pull request (#\d+) from ", subject)
        yield (body.strip().split("\n")[0], merged[1]) if merged else (subject, None)


def read(title):
    """The type, the scope, whether it breaks something, and the text of a conventional commit."""
    found = re.fullmatch(r"(\w+)(?:\(([^)]*)\))?(!)?: (.+)", title)
    return (found[1], found[2], bool(found[3]), found[4]) if found else (None, None, False, title)


def following(newest, titles):
    """Counts up the last number, or the middle one if something breaks."""
    major, minor, patch = number(newest)
    if any(read(title)[2] for title in titles):
        return f"{major}.{minor + 1}.0"
    return f"{major}.{minor}.{patch + 1}"


def next_version(known):
    # The pull request that raises this number decides the version. All others are counted from there.
    wanted = re.search(r'^version = "([\d.]+)\+', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    newest = max(known, key=number, default=None)
    if newest is None or number(wanted) > number(newest):
        return wanted
    same = not git("diff", "--name-only", known[newest], "HEAD", "--", *SOURCES)
    if same and (LAST / f"{PROGRAM}.version").is_file():
        return None
    return following(newest, [title for title, _ in changes(known[newest])])


def notes(version, previous, merged):
    text = []
    if previous is None:
        text.append(f"The first release of Puffkin. [What works and what doesn't]({PAGE}/blob/v{version}/STATUS.md)")
    else:
        groups = {}
        for title, pull in merged:
            kind, scope, breaks, what = read(title)
            group = "Needs a change from you" if breaks else GROUPS.get(kind)
            groups.setdefault(group, []).append(
                "- " + (f"**{scope}:** " if scope else "") + what + (f" ({pull})" if pull else ""))
        for group in ["Needs a change from you", *GROUPS.values()]:
            if group in groups:
                text.append(f"## {group}\n\n" + "\n".join(groups[group]))
        text.append(f"[All changes]({PAGE}/compare/v{previous}...v{version})")
    text.append(f"`{ARCHIVE}` runs on Linux on x86-64 with glibc 2.36 or newer, such as Debian 12 or Ubuntu 24.04. "
                f"[How to start it]({PAGE}/blob/v{version}/README.md#download-and-build)")
    text.append(f"`{MOD.name}` is an optional mod for players. "
                f"[What it does]({PAGE}/blob/v{version}/client-mod/README.md)")
    return "\n\n".join(text) + "\n"


def sign(comment):
    """Signs the archive in a container without network, and checks it with the key that servers have."""
    with (ROOT / "ci/Dockerfile").open("rb") as file:
        image = subprocess.run(["docker", "build", "--quiet", "--tag", "puffkin-ci", "-"], stdin=file, check=True,
                               stdout=subprocess.PIPE, text=True).stdout.strip()
    script = ('minisign -S -s /release.key -x "$1.minisig" -t "$2" -m "$1" '
              '&& minisign -V -p /release.pub -x "$1.minisig" -m "$1"')
    subprocess.run([
        "docker", "run", "--rm", "--network", "none", "--workdir", "/out", "--volume", f"{OUT}:/out",
        "--volume", f"{KEY}:/release.key:ro", "--volume", f"{ROOT}/crates/puffkin/release.pub:/release.pub:ro",
        image, "sh", "-c", script, "sh", ARCHIVE, comment], check=True)


def github(method, address, content=None, kind="application/json", size=None):
    if kind == "application/json" and content is not None:
        content = json.dumps(content).encode()
    headers = {"Authorization": f"Bearer {os.environ['GITHUB_TOKEN']}", "User-Agent": "Puffkin",
               "Accept": "application/vnd.github+json", "Content-Type": kind}
    if size is not None:
        headers["Content-Length"] = str(size)
    request = urllib.request.Request(address, content, headers, method=method)
    with urllib.request.urlopen(request, timeout=300) as response:
        answer = response.read()
    return json.loads(answer) if answer else None


def upload(release, file):
    """GitHub closes the connection of some uploads. What it kept of one has to go before the next try."""
    address = f"{release['upload_url'].partition('{')[0]}?name={file.name}"
    for left in reversed(range(UPLOAD_TRIES)):
        try:
            with file.open("rb") as content:
                github("POST", address, content, "application/octet-stream", file.stat().st_size)
            return
        except OSError as error:
            if not left:
                raise
            print(f"Uploading {file.name} again: {error}")
        time.sleep(UPLOAD_PAUSE)
        for asset in github("GET", f"{release['url']}/assets"):
            if asset["name"] == file.name:
                github("DELETE", asset["url"])


def publish():
    line = (OUT / f"{PROGRAM}.version").read_text().strip()
    version = re.fullmatch(r"puffkin ([\d.]+)\+\S+ \(release, commit [0-9a-f]{40}\)", line)[1]
    known = releases()
    previous = max(known, key=number, default=None)
    # The version is a part of what gets signed, so nobody can pass off an old release as a new one.
    sign(f"{line} {ARCHIVE}")

    api = f"https://api.github.com/repos/{REPOSITORY}/releases"
    # Nobody sees a draft, and it only sets the tag once it is published.
    release = github("POST", api, {
        "tag_name": f"v{version}", "target_commitish": git("rev-parse", "HEAD").strip(), "name": f"Puffkin {version}",
        "body": notes(version, previous, changes(known[previous]) if previous else []), "draft": True})
    try:
        for file in [OUT / ARCHIVE, OUT / f"{ARCHIVE}.minisig", OUT / f"{ARCHIVE}.sha256", MOD]:
            upload(release, file)
        github("PATCH", release["url"], {"draft": False, "make_latest": "true"})
    except BaseException:
        github("DELETE", release["url"])
        raise
    print(f"{PAGE}/releases/tag/v{version}")

    shutil.rmtree(LAST, ignore_errors=True)
    LAST.mkdir(parents=True)
    for file in [*OUT.glob(f"{PROGRAM}*"), OUT / "gametests.xml"]:
        shutil.copy(file, LAST)


def main(command):
    if command == "next":
        print(next_version(releases()) or "")
    elif command == "keep":
        # Jenkins ignores the report of the GameTests if it looks older than the build.
        shutil.copytree(LAST, OUT, copy_function=shutil.copy, dirs_exist_ok=True)
    elif command == "publish":
        publish()
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main(*sys.argv[1:] or [""])
