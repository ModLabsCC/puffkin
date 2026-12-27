"""Checks how the parity report counts, without running a server."""

import json
import struct
import tempfile
import unittest
from pathlib import Path

import report
import soulshale
import vanilla
from report import OFF, RANDOM, UNSUPPORTED, UNTESTED, VERIFIED


def trace(health, x=0.0):
    pig = ["minecraft:pig", bits(x), 0, 0, 0, 0, 0, {"name": "pig", "hp": health}]
    frame = {"tick": 0, "blocks": [1, 0], "block_ticks": [], "fluid_ticks": [], "entities": [pig]}
    return {"region": [[0, 0, 0], [0, 0, 0]], "palette": ["minecraft:air"], "frames": [frame]}


def bits(value):
    return struct.unpack("<q", struct.pack("<d", value))[0]


class ReportTests(unittest.TestCase):
    def verdict(self, *runs):
        with tempfile.TemporaryDirectory() as folder:
            paths = [Path(folder, f"{i}.json") for i in range(len(runs) + 2)]
            for path, content in zip(paths, [{}, trace(1), *runs]):
                path.write_text(json.dumps(content), encoding="utf-8")
            return report.verdict(("pig", *paths[:2], paths[2:]))

    def test_a_difference_is_random_only_if_our_runs_disagree(self):
        self.assertEqual(self.verdict(trace(1), trace(1))["states"], [VERIFIED, VERIFIED])
        self.assertEqual(self.verdict(trace(2), trace(2))["states"], [OFF, OFF])
        self.assertEqual(self.verdict(trace(2), trace(3))["states"], [RANDOM, RANDOM])
        self.assertEqual(self.verdict(trace(1), trace(3))["states"], [RANDOM, RANDOM])

    def test_movement_only_counts_in_the_strict_comparison(self):
        self.assertEqual(self.verdict(trace(1, 0.5), trace(1, 0.5))["states"], [OFF, VERIFIED])

    def test_only_what_our_runner_cannot_do_is_not_runnable(self):
        unsupported, crashed = {"error": "unsupported world"}, {"error": "crashed: 101"}
        self.assertEqual(self.verdict(unsupported, unsupported)["states"], [UNSUPPORTED] * 2)
        self.assertEqual(self.verdict(crashed, crashed)["states"], [OFF, OFF])
        self.assertEqual(self.verdict(trace(1), crashed)["states"], [OFF, OFF])

    def answers(self, vanilla, ours, **more):
        frame = trace(1)["frames"][0]
        both = [{**trace(1), "frames": [{**frame, "feedback": ["/say", *lines]}]} for lines in (vanilla, ours)]
        return sorted(soulshale.compare(*both, **more))

    def test_answers_match_however_the_text_is_written(self):
        short = 'msg {"translate":"a","with":[1,"b"]}'
        long = 'msg {"with":[{"text":"1"},{"text":"b","extra":[]}],"translate":"a","type":"translatable"}'
        self.assertEqual(self.answers([short, "result true 1"], [long, "result true 1"]), [])
        self.assertEqual(self.answers([short, "result true 1"], [long, "result true 2"]), ["answers", "styles"])
        self.assertEqual(self.answers([short], []), ["answers", "styles"])
        self.assertEqual(self.answers([short], [], prepared=0), [])

    def test_the_look_of_an_answer_only_counts_in_the_strict_comparison(self):
        plain = 'msg {"text":"[","extra":[{"translate":"stone"},"]"]}'
        hover = 'msg {"translate":"chat.square_brackets","with":[{"translate":"stone"}],"color":"white"}'
        self.assertEqual(self.answers([hover], [plain]), ["styles"])
        self.assertNotIn("styles", soulshale.WORLD_ASPECTS)
        self.assertIn("answers", soulshale.WORLD_ASPECTS)

    def test_code_takes_the_best_result_and_ignores_the_empty_server(self):
        states = {vanilla.IDLE: VERIFIED, "good": VERIFIED, "bad": OFF, "dice": RANDOM}
        verdicts = {name: {"states": [state, state]} for name, state in states.items()}
        scenarios = report.Scenarios(verdicts)
        ran = lambda *names: sum(scenarios.bit[name] for name in names)
        self.assertEqual(scenarios.state(ran("good", "bad", "dice"), 0), VERIFIED)
        self.assertEqual(scenarios.state(ran("bad", "dice"), 0), OFF)
        self.assertEqual(scenarios.state(ran("dice"), 0), RANDOM)
        self.assertEqual(scenarios.state(ran(vanilla.IDLE), 0), UNTESTED)
        self.assertEqual(scenarios.counts(ran(vanilla.IDLE, "good", "bad")), [2, 1, 1])

    def test_functions_get_the_type_they_belong_to(self):
        source = """impl<T: Mob> Goal for Eat<T> {
    pub fn can_start(&self) -> bool {
        true
    }
}

pub(crate) const fn free() {}
"""
        self.assertEqual(report.rust_functions(source.splitlines()), [(2, "Eat::can_start"), (7, "free")])


if __name__ == "__main__":
    unittest.main()
