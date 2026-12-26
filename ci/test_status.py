"""Checks what the website gets to see. Run: python3 -m unittest discover -s ci"""

import json
import unittest

import status

PARITY = """# Vanilla parity status

Where Puffkin matches Minecraft Java 26.4.1 and where it doesn't. As of 2026-12-26.

## Scenarios

| What has to match | Matches | Differs | Random | Not runnable |
| :-- | --: | --: | --: | --: |
| Gameplay: blocks and items | 618 | 313 | 3 | 9 |
| Everything, also position | 335 | 594 | 5 | 9 |

## Vanilla's code by category

| Category | Matches | Differs | Random | Not runnable | No scenario |
| :-- | --: | --: | --: | --: | --: |
| **All** | **48%** | **10%** | **0%** | **1%** | **40%** |
| Loot | 25% | 17% | 0% | 0% | 59% |

## World generation

| World | Chunks in the report | Chunks in other worlds | Match |
| :-- | --: | --: | --: |
| Overworld | 1664 | 10112 | 100% |
| Nether | 208 | 1440 | 99% |

## Another section
"""

STATUS = """# Status

## Compatibility

| Group | What | State | Details |
| :-- | :-- | :-- | :-- |
| Mods | [Axiom](https://axiom.moulberry.com) | Works | Built in. |

## Memory

| Situation | Puffkin | BlazeFolia |
| :-- | --: | --: |
| 5 players | 197 | 635 |

Measured on 2026-12-22. One short run each.
"""


class StatusTests(unittest.TestCase):
    def test_reads_both_files(self):
        got = status.read(PARITY, STATUS)
        self.assertEqual(got["minecraft"], "26.4.1")
        self.assertEqual(got["parity"]["asOf"], "2026-12-26")
        self.assertEqual(got["parity"]["scenarios"], {"matches": 618, "differs": 313, "random": 3, "notRunnable": 9})
        self.assertEqual(got["parity"]["exact"], 335)
        self.assertEqual(got["parity"]["code"], {"matches": 48, "differs": 10, "random": 0, "notRunnable": 1, "untested": 40})
        self.assertEqual(got["parity"]["categories"], [{"name": "Loot", "matches": 25, "differs": 17, "random": 0, "notRunnable": 0, "untested": 59}])
        self.assertEqual(got["parity"]["worlds"], [
            {"name": "Overworld", "chunks": 11776, "match": 100},
            {"name": "Nether", "chunks": 1648, "match": 99},
        ])
        self.assertEqual(got["compatibility"], [
            {"group": "Mods", "name": "Axiom", "link": "https://axiom.moulberry.com", "state": "works", "details": "Built in."},
        ])
        self.assertEqual(got["memory"], {
            "rows": [{"name": "5 players", "puffkin": 197, "blazefolia": 635}],
            "note": "Measured on 2026-12-22. One short run each.",
        })

    def test_refuses_what_it_does_not_understand(self):
        for old, new in [("As of 2026-12-26", "Today"), ("| Loot | 25% |", "| Loot | many |"), ("## World generation", "## Worlds")]:
            with self.subTest(new), self.assertRaises(ValueError):
                status.read(PARITY.replace(old, new), STATUS)
        for old, new in [("| Works |", "| Maybe |"), ("com) |", "com) 6 |"), ("Built in.", "`Built` in."), ("| Situation | Puffkin | BlazeFolia |", "| Situation | BlazeFolia | Puffkin |")]:
            with self.subTest(new), self.assertRaises(ValueError):
                status.read(PARITY, STATUS.replace(old, new))

    def test_understands_the_real_files(self):
        got = json.loads(status.main())
        self.assertGreater(got["parity"]["scenarios"]["matches"], 0)
        self.assertGreater(len(got["parity"]["categories"]), 10)


if __name__ == "__main__":
    unittest.main()
