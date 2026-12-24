# Vanilla parity

Run from the repository root with Python 3.11+ and the project Rust toolchain.
Rebuild after changing Puffkin. The Python commands use the debug example
in Cargo's target directory or a path supplied with `--binary`.

```sh
python3 -m unittest discover -s tools/parity
python3 tools/parity/parity.py check
cargo build --locked -p puffkin-core --example parity_replay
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
cargo build --locked -p puffkin-core --example scenario_replay
python3 tools/parity/soulshale.py run --soulshale "$SOULSHALE" --binary target/debug/examples/scenario_replay --out "$OUT"
python3 tools/parity/soulshale.py run --soulshale "$SOULSHALE" --binary target/debug/examples/scenario_replay --out "$OUT" --details "player_dig*"
python3 tools/parity/soulshale.py repeat --soulshale "$SOULSHALE" --old "$OLD" --new "$NEW" --out "$OUT" item_mace_smash
```

`run` counts the scenarios that match in every tick, and `--details` also
prints the first difference of each. A full run takes a few minutes and leaves
out the natural spawning scenarios unless you name them. `repeat` runs two
builds several times and lists only what is better or worse in every run,
because most of our random numbers are not seeded like vanilla's.
