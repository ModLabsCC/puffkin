# Testing Puffkin

## Vanilla parity checks

For changes to mechanics, start with a small deterministic scenario. This workflow draws on [Soulshale's parity tests](https://github.com/hthoene/soulshale/blob/f904556d085647f86f3bb1dbb3856ea5908ca675/docs/development.md#parity-tests). Puffkin's [recorder and replay runner](tools/parity/README.md) compares block ticks, inventory transfers, text displays, item displays, block displays and interaction entities with vanilla. The fixed cases run without Java after building the Rust example.

```sh
cargo build --locked -p puffkin-content --example parity_replay
python3 tools/parity/parity.py quick
```

Use [seeded comparisons](tools/parity/README.md#record-and-randomize) to explore more inputs. Save and replay any mismatch before changing the implementation.

### Pick the check that matches the change

Run commands from the repository root in a disposable checkout. Check the output for the named test and a nonzero test count. A successful command with no matching tests provides no coverage.

**Terrain.** This test compares the overworld surface at seed 13579 and chunk (-2, 15) with a [saved reference](assets/tests/no_blend_no_beard_surface_13579_-2_15.chunk). Its scope is the surface stage with blending and structure adaptation disabled. For broader coverage, use the filter `proto_chunk_test::dumps`.

```sh
cargo test --locked -p puffkin-world --lib no_blend_no_beard_surface_13579_minus2_15
```

**Gameplay.** The [activator rail test](crates/puffkin-builtin-tests/src/rails_and_fluids_extended.rs) places ten rails and powers the first. After one idle tick it expects the ninth rail to be powered and the tenth to be off. This tests the distance boundary. A change to propagation timing also needs observations before and after that check.

```sh
cargo run --locked --bin puffkin -- --tests puffkin:activator_rail_deenergizes_beyond_8_blocks --verify
```

### Compare a new scenario

1. Record the vanilla version, dimension, seed, starting state and input schedule. Match difficulty, gamerules and loaded chunks. Use a disposable world. Keep the reference independent of Puffkin.
2. Apply the same inputs to the reference, starting revision and candidate. For timing changes, align tick zero with the first input and compare ordered events and state after each tick. For persistence, repeat after saving and reopening.
3. At the first difference, retain the input, tick, expected value and actual value. Reduce the case to a focused regression test. Repeat nondeterministic cases before attributing a difference to the change.
4. Record the source version and scenario alongside new reference data. Recapture from vanilla when inputs or the target version change. Review differences before updating expectations.
5. Report the exact scope verified. A GameTest can establish a regression check without proving vanilla equivalence. Track deliberate differences separately from unresolved mismatches. Measure performance only after verifying comparable work.

## Creating a GameTest

Minecraft has a built-in GameTest system. It places a test structure in the world, runs the test, and reports a pass or failure. A test instance JSON file names the structure and sets the test type and time limit. See the [Test Instance Definition](https://minecraft.wiki/w/Test_instance_definition) for the JSON format.

- **Block based test:** The structure contains test blocks. A START block starts the test. An ACCEPT block marks a pass. A FAIL block marks a failure. This type does not need a Rust test function.
- **Function test:** The test instance names a registered function. In Puffkin, the function uses Rust code to set up the test and check the result. It can use `minecraft:empty` as its structure.

## Block based tests

Block based tests use redstone and test blocks inside a saved structure. [This video on test blocks](https://www.youtube.com/watch?v=6elLSg0y7X4) shows the in-game controls.

1. Join a Puffkin server as an operator in Creative mode. Run `/test create puffkin:redstone_example 5 4 5` to make a test area and a test instance block. Build the behavior you want to check inside the area.
2. Get test blocks with `/give @s minecraft:test_block`. Place exactly one in **START** mode. It emits a one-tick redstone pulse when the test begins. Wire the expected outcome to a test block in **ACCEPT** mode and any incorrect outcome to one in **FAIL** mode. A **LOG** block can record a message when powered. Set each block's mode and optional message in its in-game screen. Include at least one ACCEPT block; the test times out if none receives power.
3. Use the test instance block's **Save** action. It writes `puffkin:redstone_example` to `<world>/generated/puffkin/structure/redstone_example.nbt`. Copy that file to `assets/tests/datapacks/puffkin-unit-test/data/puffkin/structure/redstone_example.nbt`.
4. Create `assets/tests/datapacks/puffkin-unit-test/data/puffkin/test_instance/redstone_example.json`:

   ```json
   {
     "type": "minecraft:block_based",
     "environment": "minecraft:default",
     "structure": "puffkin:redstone_example",
     "max_ticks": 20
   }
   ```

The structure ID must match the saved structure path. Set `max_ticks` long enough for the redstone circuit to reach ACCEPT or FAIL.

## Function tests

A builtin function test needs a Rust function, a registry entry, and a test instance JSON file. Use a nearby test in `crates/puffkin-builtin-tests/src/` as a model.

### 1. Write the test function

Add the function to an existing module or a new module under `crates/puffkin-builtin-tests/src/`. A new module also needs a `mod` declaration in `lib.rs`.

```rust
use puffkin_data::Block;
use puffkin_gametest::{GameTestContext, GameTestResult};
use puffkin_util::math::position::BlockPos;

pub(super) async fn test_stone_example(test: GameTestContext) -> GameTestResult<()> {
    test.set_dimensions(5, 4, 5).await?;
    test.build_floor(5, 5, &Block::STONE).await?;

    let position = BlockPos::new(2, 1, 2);
    test.set_block_default(&position, &Block::STONE).await?;
    test.assert_block_present(&position, &Block::STONE).await?;

    test.succeed();
    Ok(())
}
```

Call `set_dimensions(width, height, depth)` first. Coordinates are relative to the test structure, starting at `(0, 0, 0)`. If the structure is larger than the requested dimensions, the larger value wins on each axis. `build_floor` fails if its width or depth exceeds the test dimensions. Placing a block outside the test dimensions also fails the test. For a condition that must become true on a later tick, use `succeed_when` or a sequence instead of calling `succeed` immediately.

### 2. Register the function

Add a line inside `ensure_builtin_test_functions_registered()` in `crates/puffkin-builtin-tests/src/lib.rs`:

```rust
register_test_function("puffkin:stone_example", example::test_stone_example);
```

The resource ID must match the `function` value in the JSON file.

### 3. Add the test instance

Create `assets/tests/datapacks/puffkin-unit-test/data/puffkin/test_instance/stone_example.json`:

```json
{
  "type": "minecraft:function",
  "environment": "minecraft:default",
  "structure": "minecraft:empty",
  "function": "puffkin:stone_example",
  "max_ticks": 20,
  "setup_ticks": 0
}
```

Use `minecraft:empty` for tests that build their own blocks. Choose `max_ticks` long enough for any scheduled assertions. If the test uses a saved structure, set `structure` to its resource ID; `set_dimensions` will keep the larger size on each axis.

## Regenerate and check

From the repository root, regenerate the test data after changing the datapack:

```bash
cargo run --locked -p puffkin-codegen -- test_instance test_environment test_function structure_template
```

If you changed Rust code, run `cargo fmt --all` and the affected crates' Clippy and test checks. Build the server and run the new GameTest from the repository root, using its test instance ID:

```bash
cargo run --bin puffkin -- --tests "puffkin:stone_example"
```

For the block based example, run `cargo run --bin puffkin -- --tests "puffkin:redstone_example"`. You can also run `/test run puffkin:redstone_example` in a server.

Use `*` in a selector to run a group of tests. For example, this command runs tests whose IDs start with `puffkin:redstone_`:

```bash
cargo run --bin puffkin -- --tests "puffkin:redstone_*" --packs assets/tests/worldgen-datapacks
```

The `--packs` folder holds a datapack that gives the tests an empty world. Without it, the server generates terrain around every test and large runs take many times longer.

A test marked `manual_only`, such as the `puffkin:redstone_observer_clock_bench` benchmark, only runs when it is selected by its full ID. Run all tests that are not marked `manual_only` by leaving the selector empty:

```bash
cargo run --bin puffkin -- --tests --packs assets/tests/worldgen-datapacks
```

You can also run `/test run puffkin:stone_example` in a server.

Dust has a second implementation for [optimized redstone](docs/superpowers/specs/2026-12-26-optimized-redstone-design.md). After a change to redstone, run the tests in this mode as well:

```bash
cargo run --bin puffkin -- --tests --packs assets/tests/worldgen-datapacks --optimized-redstone
```

The GameTest server doesn't read `puffkin.toml`. The line `Starting GameTests` in the log says whether optimized redstone is on.

[GameTests before a push](AGENTS.md#gametests-before-a-push) explains which tests to run for a change.

## Frequently asked questions

### Why can't the server find my test?

The test instance data is embedded in the Puffkin binary through code generation. If you add or change a test instance JSON file or a saved structure, regenerate the data and rebuild the server. Check that the JSON file name matches the test ID in the command. For a block based test, check that `structure` matches the NBT path and that the saved structure contains START and ACCEPT blocks. For a function test, check that `function` matches the registered function ID.

```bash
cargo run --locked -p puffkin-codegen -- test_instance test_environment test_function structure_template
cargo build --bin puffkin
```

### When must I regenerate the test data?

Run code generation each time you add or change a test instance JSON file or a saved structure. Do this before you run the test. A rebuild alone does not update the generated test data.
