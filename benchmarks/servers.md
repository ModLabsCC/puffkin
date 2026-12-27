# Puffkin next to other servers

`servers.py` runs the same tests on several servers and writes [servers.json](servers.json). `ci/status.py` takes the median of each number from there, and [puffcube.net/puffkin](https://puffcube.net/puffkin) shows them. Never change servers.json by hand.

For now these are Vanilla and Puffkin. `servers.py` also knows Paper, Folia, BlazeFolia, Pumpkin and Soulshale.

## Run it

[ci/testbench.sh](../ci/testbench.sh) runs everything in Docker on the Jenkins node, with the build of `main` that Puffcube gets. The Jenkins job `testbench` does that every night, but only with the basic tests `startup`, `empty`, `players`, `chunks` and `tnt`, which takes about 13 minutes. To start it by hand, choose *Build with Parameters* there and pick `basic`, `all` or a single test from the list. `all` takes about half an hour, and no other build can run on the node in that time. The job is temporary and only exists as long as the branch `testbench`, whose only difference to `main` is its Jenkinsfile.

The job keeps `servers.json`. Commit it here to put its numbers on the website, but look at `noise` and `problem` first.

Without Docker you need Linux, Python 3.11 and Java 25:

```sh
cargo build --release -p puffkin -p puffkin-bench-bots
python3 benchmarks/servers.py --accept-eula --bots target/release/puffkin-bench-bots \
  --out target/servers.json vanilla=server.jar puffkin=target/release/puffkin
```

Choose `--cpus` so that each one is a core of its own (`lscpu -e`). The test players need other cores (`--bot-cpus`). A run replaces only the results of the servers and the tests (`--scenarios`) it was asked for.

## The rules

- Every server gets four cores. On the node, the server and the players have 10 GiB of memory together. Java servers run as `java -Xmx6G -jar server.jar nogui`. The launchers unpack themselves once before the first test.
- Settings stay as they come, apart from the seed (42), a view and simulation distance of 10, creative mode, flying, easy difficulty, 300 slots, and no accounts, whitelist or spawn protection. Puffkin also gets `mode = "optimized"` for redstone, because Puffcube sets that for every server unless the owner turns it off. The redstone test fails if that mode is off, or if its redstone does not run at 20 ticks a second like in vanilla.
- Every test starts the server in a new folder with a new world.
- [`puffkin-bench-bots`](../tools/puffkin-bench-bots) plays the players. It speaks the protocol of 26.3 and 26.4 and shares no code with Puffkin. Folia and BlazeFolia are at 26.3.
- `noise` in servers.json is how much of the server's four cores other programs used during the test, with 1 for all of them. A test waits until that is below a limit (`--noise`), which is 0.25 on the node because other services run there all the time. All tests together wait at most 5 minutes. A test that was disturbed runs once more, and the quieter one counts.
- A server that crashes, throws players out or runs out of time gets `problem` instead of numbers. It counts as failed if that happens in at least half of its runs.
- Each test has its own time limit, which is in the table and in `SCENARIOS`. After that, the server is killed and the next test starts. A test that ran out of time is not tried again in the same run.
- All tests run three times (`--rounds`), each one once before the first one runs again. No new test starts after 90 minutes (`--minutes`). On the node, each test runs once, and none starts after 20 minutes.

## The tests

| Name | What happens | What counts | Limit |
| :-- | :-- | :-- | --: |
| `startup` | A player tries to join from the moment the program starts, first in a new world and then after a restart | Seconds until the 5 × 5 chunks around the player are there | 120 s |
| `empty` | A new world without players | Resident memory and processor time one minute after the server is ready | 120 s |
| `players` | 200 players in eight groups of 25 walk around on stone floors, 1,024 blocks from group to group | Tick time, tick rate, memory and processor time over 20 seconds, after 30 seconds of warming up | 240 s |
| `chunks` | Eight players teleport to new places, 2,048 blocks from each other, and once more after a warm-up round | New chunks that arrive, divided by the time until everybody has their whole view | 240 s |
| `animals` | 4,000 cows, sheep, pigs and chickens in one pen below a player | Tick time over 15 seconds, after 20 seconds of warming up | 150 s |
| `far_animals` | The same pen with `forceload`, and the only player 2,000 blocks away | The same | 150 s |
| `monsters` | 2,000 zombies, skeletons, creepers, spiders and slimes in a dark hall with 36 villagers behind glass | The same | 150 s |
| `villagers` | 400 villagers, each with a bed and a job | The same | 150 s |
| `redstone` | 93 observer clocks, each with 15 redstone dust and a sticky piston | The same | 150 s |
| `items` | 2,000 items that cannot merge or be picked up | The same | 150 s |
| `tnt` | 25 × 32 × 25 TNT in the air and one more that goes off in the middle | Seconds until the last explosion, once 100 ticks have passed without another | 180 s |

The six scenes and the idea behind them come from the benchmarks of [Soulshale](https://github.com/hthoene/soulshale). The player counts the mobs and items before the measurement starts, so a server that lost some of them fails.

## Reading the numbers

- `mspt` is the mean time per tick from `tick query`, and `p95` the time that 95 of 100 ticks stay under. Folia and BlazeFolia have no such command, so theirs comes from `tps` and is the busiest region's. They have no `p95`.
- `tps` comes from the game time that players receive, on Folia and BlazeFolia from the slowest region.
- Vanilla handles what players send before each tick and leaves that out of `mspt`. With 200 players that is most of its work, so its `tps` is far lower than `mspt` suggests. Compare `tps` there.
- A server that leaves out part of the game has less to do in a tick. Look at [the parity](../PARITY.md) before calling it faster.
- Test players do not build, fight or trade. Do not plan the limits of a real server with these numbers.
