"""Prints PARITY.md, STATUS.md, benchmarks/servers.json and who built Puffkin for https://puffcube.net/puffkin.

The people come from the Git history, which has to be complete. If this checkout is not, name another one.

It stops with an error if a table no longer looks as expected, so the website never shows a
wrong number. Rename a heading or a column here too, and in Puffcube if a key changes.
"""

import json
import re
import sys
from pathlib import Path
from statistics import median

import contributors

ROOT = Path(__file__).resolve().parent.parent
STATES = {"Works": "works", "Partly": "partly", "Untested": "untested", "No": "no"}


def section(text, title):
    found = re.search(rf"^## {re.escape(title)}\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not found:
        raise ValueError(f'There is no section "{title}"')
    return found[1]


def table(text, title, columns):
    """The rows of the first table in a section, without Markdown's bold."""
    lines = [line for line in section(text, title).splitlines() if line.startswith("|")]
    rows = [[cell.strip().replace("**", "") for cell in line.strip("|").split("|")] for line in lines]
    if len(rows) < 3 or rows[0] != columns or any(len(row) != len(columns) for row in rows):
        raise ValueError(f'The table in "{title}" needs the columns {columns}')
    return rows[2:]


def find(pattern, text):
    found = re.search(pattern, text)
    if not found:
        raise ValueError(f"Nothing matches {pattern}")
    return found[1]


def percent(cell):
    return int(find(r"^(\d+)%$", cell))


def read(parity, status):
    counts = ["Matches", "Differs", "Random", "Not runnable"]
    gameplay, exact = table(parity, "Scenarios", ["What has to match", *counts])
    if not gameplay[0].startswith("Gameplay") or not exact[0].startswith("Everything"):
        raise ValueError('"Scenarios" needs the rows "Gameplay" and "Everything"')
    keys = ["matches", "differs", "random", "notRunnable", "untested"]
    total, *categories = [
        {"name": name, **dict(zip(keys, map(percent, cells)))}
        for name, *cells in table(parity, "Vanilla's code by category", ["Category", *counts, "No scenario"])
    ]
    if total.pop("name") != "All":
        raise ValueError('The first category has to be "All"')
    compatibility = []
    for group, what, state, details in table(status, "Compatibility", ["Group", "What", "State", "Details"]):
        if state not in STATES:
            raise ValueError(f'"{state}" is none of {list(STATES)}')
        link = re.fullmatch(r"\[(.+)\]\((https://.+)\)", what)
        name, to = link.groups() if link else (what, None)
        if re.search(r"[\[\]`*]", name + details):
            raise ValueError(f'The website shows "{what}" as plain text. Only the whole name can be a link')
        compatibility.append({"group": group, "name": name, "link": to, "state": STATES[state], "details": details})
    return {
        "minecraft": find(r"Minecraft Java (\d[\d.]*\d)", parity),
        "parity": {
            "asOf": find(r"As of (\d{4}-\d\d-\d\d)", parity),
            "scenarios": dict(zip(keys, map(int, gameplay[1:]))),
            "exact": int(exact[1]),
            "code": total,
            "categories": categories,
            "worlds": [
                {"name": name, "chunks": int(ours) + int(others), "match": percent(match)}
                for name, ours, others, match in table(
                    parity, "World generation", ["World", "Chunks in the report", "Chunks in other worlds", "Match"]
                )
            ],
        },
        "compatibility": compatibility,
        "memory": {
            "rows": [
                {"name": name, "puffkin": int(ours), "blazefolia": int(theirs)}
                for name, ours, theirs in table(status, "Memory", ["Situation", "Puffkin", "BlazeFolia"])
            ],
            "note": find(r"(?m)^(Measured on .+)$", section(status, "Memory")),
        },
    }


def middle(runs):
    """The median of each number, or the problem if most runs had one."""
    good = [run for run in runs if "problem" not in run]
    if len(good) * 2 <= len(runs):
        return {"problem": next(run["problem"] for run in runs if "problem" in run)}
    return {name: round(median(run[name] for run in good), 3) for name in good[0] if name != "noise"}


def benchmarks(data):
    """What benchmarks/servers.py measured on each server."""
    return {
        "machine": find(r"^(\S.*?)(?: \d+-Core Processor)?$", data["machine"]),
        "servers": [
            {
                "id": name,
                "version": find(r"^(\S.*)$", entry["version"]),
                "minecraft": find(r"^(\d[\d.]*\d)$", entry["minecraft"]),
                "measured": find(r"^(\d{4}-\d\d-\d\d)$", entry["measured"]),
                "results": {scenario: middle(runs) for scenario, runs in entry["runs"].items()},
            }
            for name, entry in data["servers"].items()
        ],
    }


def files():
    texts = [(ROOT / name).read_text(encoding="utf-8") for name in ("PARITY.md", "STATUS.md")]
    measured = json.loads((ROOT / "benchmarks/servers.json").read_text(encoding="utf-8"))
    return {**read(*texts), "benchmarks": benchmarks(measured)}


if __name__ == "__main__":
    people = contributors.read(sys.argv[1] if len(sys.argv) > 1 else ROOT)
    print(json.dumps({**files(), "contributors": people}, separators=(",", ":")))
