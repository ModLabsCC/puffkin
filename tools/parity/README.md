# Vanilla parity

[The parity report](#the-parity-report) shows where Puffkin stands and what is
off. The other sections are about checking single changes.

Run from the repository root with Python 3.11+ and the project Rust toolchain.
Rebuild after changing Puffkin. The Python commands use the debug example
in Cargo's target directory or a path supplied with `--binary`.

```sh
python3 -m unittest discover -s tools/parity
python3 tools/parity/parity.py check
cargo build --locked -p puffkin-content --example parity_replay
python3 tools/parity/parity.py quick
python3 tools/parity/parity.py replay tools/parity/entities.json
```

`check` validates the version, recorder sources, case definitions, trace shape
and digest without launching a server. `quick` also replays both committed
recordings on Puffkin. Restrict either command with `--suite blocks` or
`--suite entities`. Each driver runs in a temporary directory. Replay works
without Java or a vanilla JAR. Use trusted local inputs and executables.

## Record and randomize

Install JDK 25 with java and javac on PATH. Set JAR to the official 26.4.1
Minecraft server bundler. The runner checks its SHA-256 against the pin in
[parity.py](parity.py) before extracting dependencies. Only use
`--accept-eula` if you accept the [Minecraft EULA](https://aka.ms/MinecraftEULA).
Keep the JAR, Java classes and generated worlds out of Git.

```sh
python3 tools/parity/parity.py fuzz --seed 42 --count 64 --jar "$JAR" --accept-eula
python3 tools/parity/parity.py record --suite blocks --jar "$JAR" --accept-eula --output tools/parity/quick.json
python3 tools/parity/parity.py record --suite entities --jar "$JAR" --accept-eula --output tools/parity/entities.json
```

Fuzz runs 1 to 64 cases per selected suite, with a fresh vanilla reference
for each batch. On a Puffkin mismatch or driver failure it saves the inputs
and vanilla observations in `target/parity-failures` or `--failures DIR`.
Run the printed replay command to reproduce the batch. Keep the report
with the first differing tick or phase. Reduce the input and add a fixed
case before fixing the engine. A vanilla launch failure has no reference
to save. Retry with the same seed.

For custom cases, pass `record --input cases.json` with a JSON array like
the recording's `cases` field. Use a separate output file. Review new
expectations against vanilla. Refresh both recordings after changing Java
sources or the Minecraft pin. The digest detects accidental edits and
does not authenticate untrusted files.

## Coverage

* **Blocks** use one active overworld chunk per lane in an 8 by 8 grid.
  Coordinates are relative to its corner at Y 270. Tick zero records
  setup. Later ticks apply actions in list order before the server tick
  and sample each watched block after it. Samples contain the numeric
  block state and total inventory count, with -1 for no container.
  [Scenarios](scenarios.py) vary pulse timing, orientation, chain length
  and inventory sizes. Separate lanes do not test cross-chunk tick order.
* **Entities** use [SNBT inputs](entities.py). Vanilla encodes the input
  and selected saved fields as typed binary NBT in hex. Replay compares
  decoded tags, bounding box dimensions, targeting and pushability after
  load, after movement and a tick, and after reloading the saved fields.
  Interaction entities receive a right click and an attack before that
  tick. Each driver checks its player's UUID and the world timestamp in
  the two action records. Display cases cover text and style, item stacks,
  block properties, transformations, lighting and interpolation settings.
  These server-side tests call entity methods directly. Client rendering,
  packets, full world restarts and plugin callbacks need separate tests.

## Soulshale's scenarios

[soulshale.py](soulshale.py) replays the vanilla recordings of
[Soulshale](https://github.com/hthoene/soulshale) and compares every tick.
[PARITY.md](../../PARITY.md) has the results and the open points. The
recordings are not part of this repository, so clone Soulshale outside of it.

```sh
cargo build --locked -p puffkin-content --example scenario_replay
python3 tools/parity/soulshale.py run --soulshale "$SOULSHALE" --binary target/debug/examples/scenario_replay --out "$OUT"
python3 tools/parity/soulshale.py run --soulshale "$SOULSHALE" --binary target/debug/examples/scenario_replay --out "$OUT" --details "player_dig*"
python3 tools/parity/soulshale.py repeat --soulshale "$SOULSHALE" --old "$OLD" --new "$NEW" --out "$OUT" item_mace_smash
```

`run` counts the scenarios that match in every tick, and `--details` also
prints the first difference of each. A full run takes a few minutes and leaves
out the natural spawning scenarios unless you name them. The replay seeds the
world and every entity like the recording, so nearly all scenarios give the
same result in every run. `repeat` runs two builds several times and lists only
what is better or worse in every run, for the few that don't.

## The parity report

[coverage.py](coverage.py) builds a report like the ones for code coverage. It
says which lines of vanilla's code Puffkin is known to match, by category,
class and method, and which Puffkin files the differences point to.

```sh
rustup component add llvm-tools
git clone https://github.com/hthoene/soulshale "$SOULSHALE"
git -C "$SOULSHALE" checkout 7afe047eb17fe6fc0657e24a7785d0de122b76e0
python3 tools/parity/coverage.py --soulshale "$SOULSHALE" --java-home "$JDK25" --accept-eula
```

Open `target/parity/report/index.html` in a browser. `summary.md` beside it
has the main tables as text, `report.json` has everything. Pass
`--accept-eula` only if you accept the
[Minecraft EULA](https://aka.ms/MinecraftEULA), because the recording runs
Mojang's server.

With 32 threads the first run takes about three hours and later ones, which keep
vanilla's recordings, about 90 minutes. It needs 16 GB of free memory and 20 GB
of disk space. Delete `target/parity/recorded` after changing the Java sources
here or the Soulshale checkout. `--report-only` rebuilds the pages from the last
results.
A run uses its own build of Puffkin, so it never touches the normal one.

### What it does

1. **Records vanilla.** Soulshale's recorder runs its scenarios and
   [ours](#our-own-scenarios) on Mojang's server, and
   [JaCoCo](https://www.jacoco.org/jacoco/) notes the lines that each one runs.
   The same server generates 125 small areas of all dimensions, of superflat
   worlds and of worlds with a single biome.
2. **Checks the game data.** [The extractor](../extractor/README.md) compares
   `assets/` with the server jar.
3. **Replays on Puffkin.** The scenarios run three times and are compared in
   every tick. The first time also notes which lines of Puffkin run. Then
   Puffkin generates the same areas.
4. **Puts it together.** A line of vanilla gets the best state of all the
   scenarios that ran it.

| State | Meaning |
| :-- | :-- |
| Matches | At least one scenario that runs this line agrees with vanilla in every tick. |
| Differs | Every scenario that runs it differs from vanilla in the same way each time, or stops with an error. |
| Random | The scenarios that run it differ, but not in the same way each time. |
| Not runnable | Only scenarios that our runner cannot start run it. |
| No scenario | No scenario runs it. |

Only code that can affect the game counts, so 100% is possible. These lines are
left out, and the report doesn't list them:

- What a dedicated server cannot run: code for the client, for tooltips and for
  the data generators. [ServerCode](vanilla/ServerCode.java) follows every call
  from the server's main method to find it. A line that a scenario runs always
  stays.
- What only developers see, like debug flags, crash reports and profiler
  reports.
- What an empty server already runs when it starts.
- The network, storage and old save files.

The switch at the top of the page chooses what has to match. "Gameplay" is
blocks, block entities, light, items, health, inventories, which entities exist,
scores, the command storage and the results and words of commands. "Everything"
adds position, motion, head turns, targets, scheduled ticks, and the colors,
hover texts and clicks in what commands say.

### Our own scenarios

Soulshale's scenarios don't run all of vanilla's code. We add more:

- [generate.py](generate.py) makes them from vanilla's own lists: every kind of
  block, every entity, item, menu, loot table, recipe and form of every command.
  A Minecraft update brings its new content along.
- [situations](situations) has the ones written by hand, for what no list leads
  to, like a raid, a village at night or a fishing player.
- [datapacks/parity](datapacks/parity) has what only data packs can use:
  functions, rewards of advancements and terrain with every density function.

Vanilla records what has to happen in all of them. When you change one, only
that one is recorded again.

To close a gap, look up a class with "No scenario" in the report and find out
what makes the game call its methods. Then add a function to the file in
`situations` that it fits. Prefer several small scenarios to a large one: the
first difference hides everything after it.

`soulshale.py` runs them too. Pass the folder of the report, and names if you
don't want all of them:

```sh
python3 tools/parity/soulshale.py run --soulshale "$SOULSHALE" --ours target/parity --binary target/debug/examples/scenario_replay --out "$OUT" --details "situation_*"
```

### How to read it

- **A line that matches isn't proven right.** It ran in a scenario whose result
  matches. A mistake that doesn't change the result stays hidden.
- **A line that differs isn't proven wrong.** The mistake can be anywhere in
  the same scenarios. The list of files that a class or scenario links to is a
  guess, made from names, comments and the scenarios both ran in. Files that
  run in few matching scenarios come first.
- **The numbers vary a little.** A few scenarios, most of them with other
  dimensions or trial spawners, don't give the same result in every run.
- **Some things are never compared:** advancements and statistics, teams and
  boss bars, who sleeps, packets, AI goals and paths, random states and a
  player's velocity. Code for them can count as a match and still be wrong.
