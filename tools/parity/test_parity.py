"""Protocol checks that need neither a built server nor a Java installation."""

import copy
import json
import tempfile
import unittest
from pathlib import Path

import entities
import parity
from scenarios import quick, randomized


class ParityTests(unittest.TestCase):
    def setUp(self):
        self.record = json.loads(parity.GOLDEN.read_text(encoding="utf-8"))
        self.cases, self.frames = parity.unpack(self.record)

    def test_reference_covers_power_boundary_and_transfer(self):
        self.assertEqual(self.cases, quick())
        traces = {c["name"]: t for c, t in zip(self.cases, self.frames, strict=True)}
        rail = traces["activator_boundary"]
        self.assertNotEqual(rail[0][8], rail[1][8])
        self.assertEqual(rail[0][9], rail[1][9])
        self.assertEqual([p[1] for p in traces["hopper_lock"][-1][:3]], [0, 0, 4])
        lamp = traces["lamp_delay"]
        self.assertNotEqual(lamp[0][0], lamp[5][0])
        self.assertEqual(lamp[0][0], lamp[6][0])

    def test_first_difference_per_scenario_in_tick_order(self):
        actual = copy.deepcopy(self.frames)
        actual[0][4][0][0] += 1
        actual[0][7][0][0] += 1
        actual[3][2][1][1] += 1
        failures = parity.compare(self.cases, self.frames, actual)
        self.assertEqual(
            [(m["name"], m["tick"]) for m in failures],
            [("hopper_lock", 2), ("lamp_delay", 4)],
        )
        self.assertEqual(failures[0]["pos"], [7, 1, 7])
        self.assertEqual(failures[0]["blazekin"][1], 2)

    def test_truncation_cannot_pass(self):
        for level in range(4):
            actual = copy.deepcopy(self.frames)
            target = actual
            for _ in range(level):
                target = target[0]
            target.pop()
            with self.assertRaises(ValueError):
                parity.compare(self.cases, self.frames, actual)

    def test_stale_recordings_are_rejected(self):
        for key in [
            "format",
            "minecraft",
            "server_sha256",
            "recorder_sha256",
            "sha256",
        ]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                parity.unpack({**self.record, key: "stale"})
        self.cases[0]["actions"][0]["pos"][1] += 1
        with self.assertRaisesRegex(ValueError, "changed scenario"):
            parity.unpack(self.record)

    def test_lanes_and_bounds(self):
        for patch in (
            {"lane": 1},
            {"ticks": -1},
            {"watch": [[16, 0, 3]]},
            {"actions": [{"tick": 999, "pos": [1, 1, 1], "block": "air"}]},
        ):
            with self.subTest(patch=patch), self.assertRaises(ValueError):
                parity.validate([{**self.cases[0], **patch}, *self.cases[1:]])

    def test_seed_reproduces_valid_inputs(self):
        batch = randomized(19191, 64)
        parity.validate(batch)
        self.assertEqual(batch, randomized(19191, 64))
        self.assertNotEqual(batch, randomized(19192, 64))
        self.assertEqual(batch[:5], randomized(19191, 5))

    def test_saved_failure_round_trip(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "failure.json"
            parity.write_record(path, parity.bundle(self.cases, self.frames))
            self.assertEqual(
                parity.unpack(json.loads(path.read_text(encoding="utf-8"))),
                (self.cases, self.frames),
            )

    def test_interaction_history_survives_reload(self):
        record = json.loads((parity.HERE / "entities.json").read_text(encoding="utf-8"))
        cases, traces = parity.unpack(record)
        self.assertEqual(cases, entities.fixtures())
        for case, trace in zip(cases, traces, strict=True):
            if case["kind"] == "interaction":
                frames = trace["frames"]
                for key in ("attacked", "interacted"):
                    self.assertEqual(
                        [frame[key] for frame in frames], [False, True, True]
                    )
                self.assertEqual(frames[0]["bounds"], frames[2]["bounds"])

    def test_incomplete_entity_recordings(self):
        record = json.loads((parity.HERE / "entities.json").read_text(encoding="utf-8"))
        cases, traces = parity.unpack(record)
        for patch in ({"bounds": [0, 0]}, {"attacked": 1}, {"data": "invalid"}):
            broken = copy.deepcopy(traces)
            broken[0]["frames"][2].update(patch)
            with self.assertRaises(ValueError):
                parity.bundle(cases, broken, "entities")
        traces[-1]["frames"].pop()
        with self.assertRaises(ValueError):
            parity.bundle(cases, traces, "entities")

    def test_entity_seed_covers_all_types(self):
        batch = entities.randomized_entities(42, 64)
        entities.validate_cases(batch)
        self.assertEqual({c["kind"] for c in batch}, set(entities.KEYS))
        self.assertEqual(batch[:8], entities.randomized_entities(42, 8))
        self.assertNotEqual(batch, entities.randomized_entities(41, 64))

    def test_wrong_jar_is_rejected_before_launch(self):
        with self.assertRaisesRegex(ValueError, "official"):
            parity.driver(self.cases, jar=parity.GOLDEN)


if __name__ == "__main__":
    unittest.main()
