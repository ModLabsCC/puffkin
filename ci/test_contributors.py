"""Checks how the people behind Puffkin are counted. Run: python3 -m unittest discover -s ci"""

import subprocess
import tempfile
import unittest

import contributors

NAMES = list(contributors.PARTS)
KNOWN = {"accounts": {contributors.hashed("old@example.com"): "Ada"}, "gone": ["Left"]}


def commit(day, *people, sha="ours", subject="fix: a bug", paths=("crates/puffkin-mobs/src/mob/bat.rs",)):
    return {"sha": sha, "day": day, "subject": subject, "people": people, "paths": paths}


def count(*history):
    return contributors.count(history, {"theirs"}, KNOWN)


class Contributors(unittest.TestCase):
    def test_one_person_with_several_addresses_is_one_person(self):
        found = count(
            commit("2026-11-30", ("Ada L.", "Old@example.com"), ("ada", "12+Ada@users.noreply.github.com")),
            commit("2027-01-01", ("Ada", "12+Ada@users.noreply.github.com"), ("Bob", "bob@example.com"), ("x", "Left@users.noreply.github.com")),
        )
        self.assertEqual(
            [(person["name"], person["linked"], person["commits"], person["months"]) for person in found["people"]],
            [("Ada", True, 2, [1, 0, 1]), ("Bob", False, 1, [0, 0, 1]), ("Left", False, 1, [0, 0, 1])],
        )
        self.assertEqual((found["since"], found["asOf"]), ("2026-11", "2027-01-01"))

    def test_only_people_count(self):
        found = count(
            commit("2026-12-01", ("dependabot[bot]", "49+dependabot[bot]@users.noreply.github.com")),
            commit("2026-12-01", ("Ada", "old@example.com"), ("Claude", "someone@example.com")),
        )
        self.assertEqual([person["name"] for person in found["people"]], ["Ada"])
        self.assertEqual(found["commits"]["puffkin"], [1])

    def test_commits_of_pumpkin_stay_theirs(self):
        ada = ("Ada", "old@example.com")
        found = count(
            commit("2026-12-01", ada, sha="theirs"),
            commit("2026-12-24", ada, subject="fix: a bug (upstream PR 5005)"),
            commit("2026-12-24", ada),
        )
        self.assertEqual(found["commits"], {"pumpkin": [2], "puffkin": [1]})

    def test_paths_of_every_time_belong_to_a_part(self):
        for path, name in {
            "pumpkin/src/block/blocks/redstone/comparator.rs": "Blocks and redstone",
            "crates/puffkin-core/src/plugin/api/events/block/block_break.rs": "Plugins",
            "crates/puffkin-core/src/net/bedrock/login.rs": "Bedrock",
            "crates/puffkin-blocks/src/bedrock.rs": "Blocks and redstone",
            "pumpkin/src/client/player_packet.rs": "Network",
            "pumpkin-world/src/generation/noise.rs": "Worlds and chunks",
            "pumpkin/src/commands/cmd_gamemode.rs": "Commands",
            "pumpkin/src/item/items/bucket.rs": "Items and inventories",
            "pumpkin/src/entity/mob/zombie.rs": "Mobs and players",
            "tools/puffkin-codegen/src/block.rs": "Game data",
            "assets/tests/datapacks/a.json": "Tests and tools",
            "tools/parity/soulshale.py": "Tests and tools",
            "pumpkin/src/server/mod.rs": "Server and settings",
        }.items():
            self.assertEqual([NAMES[i] for i in contributors.parts([path, "Cargo.lock"])], [name], path)

    def test_a_commit_counts_once_in_every_part_it_touches(self):
        paths = ("crates/puffkin-mobs/src/a.rs", "crates/puffkin-mobs/src/b.rs", "crates/puffkin-items/src/c.rs")
        found = count(commit("2026-12-01", ("Ada", "old@example.com"), paths=paths))
        touched = {part["name"]: part["puffkin"] for part in found["parts"] if any(part["puffkin"])}
        self.assertEqual(touched, {"Items and inventories": [1], "Mobs and players": [1]})
        self.assertEqual(sum(found["people"][0]["parts"]), 2)

    def test_reads_git(self):
        with tempfile.TemporaryDirectory() as folder:
            git = lambda *args: subprocess.run(["git", "-C", folder, *args], check=True, capture_output=True)
            git("init")
            message = "feat: ä\n\nText\n\nCo-authored-by: Bob <bob@example.com>\nCo-authored-by: Cy <cy@example.com>"
            who = ["-c", "user.name=Ada", "-c", "user.email=old@example.com", "-c", "commit.gpgsign=false"]
            git(*who, "commit", "--allow-empty", "--date=2030-01-01T00:00:00Z", "-m", message)
            [found] = contributors.commits(folder)
            self.assertEqual(found["people"], [("Ada", "old@example.com"), ("Bob", "bob@example.com"), ("Cy", "cy@example.com")])
            self.assertEqual(found["subject"], "feat: ä")
            self.assertLess(found["day"], "2030")
            git("clone", "--depth", "1", f"file://{folder}", f"{folder}/shallow")
            with self.assertRaisesRegex(ValueError, "whole history"):
                list(contributors.commits(f"{folder}/shallow"))


if __name__ == "__main__":
    unittest.main()
