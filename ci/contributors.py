"""Counts who built Puffkin and Pumpkin, for https://puffcube.net/puffkin/contributors.

The website never gets an email address or a commit message. ci/accounts.json has the GitHub
accounts behind hashed addresses. To look for new ones: python3 ci/contributors.py ask
"""

import hashlib
import json
import re
import subprocess
import sys
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ACCOUNTS = Path(__file__).with_name("accounts.json")
# The last commit of Pumpkin in our history. UPSTREAM.md has more about it.
PUMPKIN = "67a5f7408ebb43da3e7695bf2e9dbd81e1a73f3a"
PORTED = re.compile(r"\(upstream PR \d+\)")
# They are named in commits, but the page is about people.
TOOLS = re.compile(r"\[bot\]$|^(claude|codex|copilot|opencode)$", re.I)
# The first match counts, and the last one is for everything else.
PARTS = {
    "Tests and tools": r"\.md$|/tests?/|^(docs|\.github|\.agents|ci|benchmarks)/|gametest|builtin-tests|test-support|profiler"
    r"|^tools/(?!\w+-codegen/|extractor/)",
    "Game data": r"^assets/|^(tools/)?extractor/|-(data|registry|codegen)/",
    "Plugins": r"plugin|wasm|worldgen-api|^v\d|-(jar|bukkit|axiom)/",
    "Bedrock": r"/bedrock/",
    "Commands": r"-commands?/|src/commands?/",
    "Worlds and chunks": r"-(world|datafix)/|src/world/",
    "Network": r"-(protocol|nbt|java-multiversion)/|src/(net|client|protocol|proxy|rcon|query)/",
    "Blocks and redstone": r"-blocks/|src/block/",
    "Items and inventories": r"-(items|inventory)/|src/(item|enchantment)/",
    "Mobs and players": r"-mobs/|src/entity/",
    "Server and settings": r"",
}
# Every change of a dependency touches them.
IGNORED = re.compile(r"(^|/)Cargo\.(toml|lock)$")
LOG = "%x01%H%x02%as%x02%cs%x02%s%x02%an <%ae>%x03%(trailers:key=Co-authored-by,valueonly,separator=%x03)%x02"


def git(repo, *args):
    return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True).stdout.decode("utf-8", "replace")


def commits(repo):
    if git(repo, "rev-parse", "--is-shallow-repository").strip() != "false":
        raise ValueError(f"{repo} doesn't have the whole history")
    log = git(repo, "-c", "core.quotePath=off", "log", "--no-merges", "--no-renames", "--name-only", f"--format={LOG}", "HEAD")
    for entry in log.split("\x01")[1:]:
        sha, written, committed, subject, people, paths = entry.split("\x02")
        people = [found.groups() for found in map(re.compile(r"\s*(.*?)\s*<(.+)>").match, people.split("\x03")) if found]
        # Nobody commits something before writing it, so the later day comes from a wrong clock.
        yield {"sha": sha, "day": min(written, committed), "subject": subject, "people": people, "paths": paths.split("\n")}


def hashed(email):
    return hashlib.sha256(email.lower().encode()).hexdigest()[:16]


def account(email, known):
    found = re.fullmatch(r"(?:\d+\+)?([^@]+)@users\.noreply\.github\.com", email, re.I)
    return known["accounts"].get(hashed(email)) or (found and found[1])


def parts(paths):
    found = {next(i for i, part in enumerate(PARTS.values()) if re.search(part, path)) for path in paths if path and not IGNORED.search(path)}
    return found or {len(PARTS) - 1}


def count(history, pumpkin, known):
    """The commits of everybody by month and by part of the server. `pumpkin` are the commits made over there."""
    history = list(history)
    first, last = (pick(commit["day"] for commit in history) for pick in (min, max))
    index = lambda day: int(day[:4]) * 12 + int(day[5:7]) - int(first[:4]) * 12 - int(first[5:7])
    months = lambda: {"pumpkin": [0] * (index(last) + 1), "puffkin": [0] * (index(last) + 1)}
    total, areas = months(), [{"name": name, **months()} for name in PARTS]
    people = {}
    for commit in history:
        month, touched = index(commit["day"]), parts(commit["paths"])
        everybody = {}
        for name, email in commit["people"]:
            login = account(email, known)
            if not TOOLS.search(login or name):
                everybody[(login or name).lower()] = {"name": login or name, "linked": bool(login) and login not in known["gone"]}
        if not everybody:
            continue
        project = "pumpkin" if commit["sha"] in pumpkin or PORTED.search(commit["subject"]) else "puffkin"
        for counts in [total, *(areas[i] for i in touched)]:
            counts[project][month] += 1
        for key, who in everybody.items():
            person = people.setdefault(key, {**who, "commits": 0, "parts": [0] * len(PARTS), "months": [0] * (index(last) + 1)})
            person["commits"] += 1
            person["months"][month] += 1
            for i in touched:
                person["parts"][i] += 1
    return {
        "since": first[:7],
        "asOf": last,
        "commits": total,
        "parts": areas,
        "people": sorted(people.values(), key=lambda person: (-person["commits"], person["name"].lower())),
    }


def read(repo):
    pumpkin = set(git(repo, "rev-list", PUMPKIN).split())
    return count(commits(repo), pumpkin, json.loads(ACCOUNTS.read_text(encoding="utf-8")))


def ask(repo):
    """Asks GitHub whose addresses these are, and keeps what it doesn't know."""
    known = json.loads(ACCOUNTS.read_text(encoding="utf-8"))
    seen = defaultdict(list)
    for commit in commits(repo):
        for _, email in commit["people"]:
            seen[email.lower()].append(commit["sha"])
    shas = sorted({sha for found in seen.values() for sha in found[:2]})

    def authors(some):
        asked = " ".join(f'c{i}:object(oid:"{sha}"){{...on Commit{{authors(first:50){{nodes{{email user{{login}}}}}}}}}}' for i, sha in enumerate(some))
        query = f'query={{repository(owner:"ModLabsCC",name:"puffkin"){{{asked}}}}}'
        answer = json.loads(subprocess.run(["gh", "api", "graphql", "-f", query], check=True, capture_output=True).stdout)
        return [author for found in answer["data"]["repository"].values() if found for author in found["authors"]["nodes"]]

    with ThreadPoolExecutor(4) as pool:
        for author in (author for some in pool.map(authors, (shas[i : i + 40] for i in range(0, len(shas), 40))) for author in some):
            if author["user"] and account(author["email"], known) != author["user"]["login"]:
                known["accounts"][hashed(author["email"])] = author["user"]["login"]
    known["accounts"] = dict(sorted(known["accounts"].items()))
    ACCOUNTS.write_text(json.dumps(known, indent=2) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__" and sys.argv[1:] == ["ask"]:
    ask(ACCOUNTS.parent.parent)
