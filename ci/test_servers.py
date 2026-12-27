"""Checks how benchmarks/servers.py builds its scenes and reads the answers of the servers."""

import re
import subprocess
import sys
import tempfile
import time
import tomllib
import unittest
from collections import Counter
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

if sys.platform != "linux":
    raise unittest.SkipTest("benchmarks/servers.py needs Linux")
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "benchmarks"))
import servers  # noqa: E402


class AnswerTests(unittest.TestCase):
    def test_reads_tick_query_of_every_server(self):
        puffkin = "Average time per tick: 72.93ms (Target: 50.00ms)\nPercentiles: P50: 68.88ms P95: 121.34ms P99: 143.38ms. Sample: 100"
        vanilla = "    Average time per tick: 14.9ms (Target: 50.0ms)\n[11:20:48] [Server thread/INFO]: System chat: Percentiles: P50: 15.5ms P95: 22.3ms P99: 32.6ms. Sample: 100"
        self.assertEqual(servers.tick_query(puffkin), {"mspt": 72.93, "p95": 121.34})
        self.assertEqual(servers.tick_query(vanilla), {"mspt": 14.9, "p95": 22.3})

    def test_takes_the_busiest_region_of_folia(self):
        report = "- Region around chunk [0,0]:\n  12.5% util at 6.25 MSPT at 20.00 TPS\n- Region around chunk [64,0]:\n  240.1% util at 1,120.50 MSPT at 0.89 TPS"
        self.assertEqual(servers.region_report(report), {"mspt": 1120.5, "tps": 0.89})

    def test_an_answer_without_numbers_is_a_problem(self):
        for read in (servers.tick_query, servers.region_report):
            with self.subTest(read.__name__), self.assertRaises(servers.Problem):
                read("Unknown or incomplete command")


class TimeTests(unittest.TestCase):
    def test_only_a_game_that_goes_on_shows_that_the_tnt_is_done(self):
        times = [(1.0, 100), (2.0, 120), (3.0, 140), (8.0, 240)]
        self.assertEqual(servers.ticks_since(1.5, times), 120)
        self.assertEqual(servers.ticks_since(9.0, times), 0)
        self.assertEqual(servers.ticks_since(None, times), 0)

    def test_a_server_that_hangs_is_killed_in_time(self):
        def hang(server):
            server.process = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"], stdout=subprocess.PIPE)
            server.process.stdout.read()
            raise servers.Problem("the server stopped")

        with tempfile.TemporaryDirectory() as work:
            options = SimpleNamespace(work=Path(work), port=1, keep=False)
            quiet = SimpleNamespace(start=lambda: None, noise=lambda used: 0.0)
            with (
                mock.patch.dict(servers.SCENARIOS, {"hang": (hang, 0.2)}),
                mock.patch.object(servers.Server, "__enter__", lambda server: server),
                mock.patch.object(servers.Server, "__exit__", lambda server, *_: server.process.wait() and None),
            ):
                start = time.monotonic()
                result = servers.attempt(options, quiet, "vanilla", "hang")
        self.assertEqual(result["problem"], "not done after 0.2 seconds")
        self.assertLess(time.monotonic() - start, 10)


class MoveTests(unittest.TestCase):
    def move(self, stats):
        ask = lambda command: {"lost": [], **stats} if command == "stats" else {}  # noqa: E731
        alive = mock.Mock(side_effect=TimeoutError)
        server = SimpleNamespace(bots=SimpleNamespace(ask=ask), run=mock.Mock(), alive=alive)
        return servers.move(server, [(0, 200, 0)] * 2, 8)

    def test_players_who_stay_do_not_have_to_load_their_view_again(self):
        self.assertEqual(self.move({"teleports": 2, "missing": 0, "complete": 2})["teleports"], 2)

    def test_waits_for_every_teleport_and_every_chunk(self):
        for stats in ({"teleports": 1, "missing": 0}, {"teleports": 2, "missing": 3}):
            with self.subTest(stats), self.assertRaises(TimeoutError):
                self.move({"complete": 10, **stats})


class SummaryTests(unittest.TestCase):
    def test_shows_the_middle_of_each_number_and_counts_problems(self):
        tnt = [{"seconds": 2.0}, {"problem": "the server stopped"}, {"seconds": 4.0}]
        data = {"servers": {"vanilla": {"runs": {"tnt": tnt}}, "puffkin": {"runs": {}}}}
        lines = [line.split() for line in servers.summary(data, ["tnt"])]
        self.assertEqual(lines, [["Vanilla", "Puffkin"], ["tnt", "seconds", "3", "-"], ["tnt", "problem", "1x", "-"]])

    def test_finds_out_which_version_ran(self):
        for line, version in (
            ("[17:10:01] [Server thread/INFO]: Starting minecraft server version 26.4.1", "26.4.1"),
            ("11:17:43  INFO     ▄ ▄███       Puffkin 0.3.0+26.4.1-26.70", "0.3.0+26.4.1-26.70"),
        ):
            self.assertEqual(servers.VERSION.search(line)[1], version)


class RedstoneTests(unittest.TestCase):
    def test_puffkin_runs_redstone_as_on_puffcube(self):
        with tempfile.TemporaryDirectory() as work:
            for engine, mode in (("puffkin", "optimized"), ("pumpkin", None)):
                folder = servers.make_folder(SimpleNamespace(work=Path(work), port=1), engine, engine)
                settings = tomllib.loads((folder / f"{engine}.toml").read_text())
                self.assertEqual(settings.get("world", {}).get("redstone", {}).get("mode"), mode)

    def test_puffkin_only_counts_if_it_is_optimized_and_as_fast_as_vanilla(self):
        packets = iter(range(0, 1000, 50))
        bots = SimpleNamespace(ask=lambda _: {"packets": next(packets)})
        for engine, said, works in (
            ("vanilla", "", True),
            ("puffkin", "Game rule puffkin:redstone_tick_rate is currently set to 20\n", True),
            ("puffkin", "Game rule puffkin:redstone_tick_rate is currently set to 200\n", False),
            ("puffkin", "Incorrect argument for command\n...redstone_tick_rate<--[HERE]\n", False),
        ):
            server = SimpleNamespace(engine=engine, bots=bots, answer=lambda _, said=said: said)
            with self.subTest(said), mock.patch("time.sleep"):
                if works:
                    servers.check_redstone(server)
                else:
                    self.assertRaises(servers.Problem, servers.check_redstone, server)


class SceneTests(unittest.TestCase):
    def test_scenes_have_what_the_player_has_to_see(self):
        for name, (build, expected) in servers.SCENES.items():
            summoned = Counter(re.findall(r"summon minecraft:(\w+)", "\n".join(build())))
            for kind, count in expected.items():
                with self.subTest(scene=name, kind=kind):
                    self.assertGreaterEqual(summoned[kind], count)

    def test_there_are_two_thousand_monsters(self):
        summoned = Counter(re.findall(r"summon minecraft:(\w+)", "\n".join(servers.monsters())))
        self.assertEqual(sum(summoned.values()) - summoned["villager"], 2000)

    def test_no_fill_is_larger_than_the_game_allows(self):
        commands = [command for build, _ in servers.SCENES.values() for command in build()]
        for command in filter(lambda command: command.startswith("fill "), commands):
            x1, y1, z1, x2, y2, z2 = map(int, command.split()[1:7])
            self.assertLessEqual((x2 - x1 + 1) * (y2 - y1 + 1) * (z2 - z1 + 1), 32768, command)


class TestbenchTests(unittest.TestCase):
    def test_the_node_runs_the_tests_it_should_on_both_servers(self):
        script = Path(__file__).with_name("testbench.sh").read_text()
        choice = script[script.index("\nminutes="):script.index("\nesac") + len("\nesac")]
        words = script.split("/benchmarks/servers.py ")[1]
        basic = ["startup", "empty", "players", "chunks", "tnt"]
        for env, wanted, minutes in (
            ({}, basic, 20),
            ({"TESTS": "basic"}, basic, 20),
            ({"TESTS": "all"}, list(servers.SCENARIOS), 45),
            ({"TESTS": "redstone"}, ["redstone"], 20),
        ):
            shell = ["sh", "-euc", f"{choice}\nvanilla=1; printf '%s\\n' {words}"]
            found = subprocess.run(shell, env=env, capture_output=True, text=True, check=True).stdout
            with self.subTest(env), mock.patch("sys.argv", ["servers.py", *found.splitlines()]):
                options = servers.arguments()
                self.assertEqual((options.scenarios, options.minutes), (wanted, minutes))
                self.assertEqual(list(options.servers), ["vanilla", "puffkin"])


if __name__ == "__main__":
    unittest.main()
