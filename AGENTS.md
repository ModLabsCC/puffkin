# Working on Puffkin

Puffkin is developed entirely with AI. Follow [CONTRIBUTING.md](CONTRIBUTING.md) and the task instructions. The same quality and evidence standards apply to every change.

## Project

Puffkin is ModLabsCC's Rust Minecraft server, derived from Pumpkin. Keep the native and Wasm APIs, world formats and upstream attribution. It is a hard fork, so nothing is merged from upstream any more. [UPSTREAM.md](UPSTREAM.md) says where it left off and lists the former names. Name new crates `puffkin-*`. `crates/puffkin/src/former_names.rs` moves servers from before the renaming over and will be removed. Don't read former names anywhere else. Bukkit plugins run through `crates/puffkin-bukkit`, which hosts the Open Bukkit Layer. `crates/puffkin-jar` converts the simple ones to Wasm instead. Fabric mods require another runtime.

Things worth knowing before you start:

- The server only speaks the newest Java protocol, `CURRENT_MC_VERSION` in `crates/puffkin-data/src/generated/packet.rs`. `puffkin-java-multiversion` translates the packets of older clients at the connection, so game code never checks a client's version. A plugin can still translate a version itself. Bedrock has a separate implementation that is still in progress.
- Game logic (block, item, entity and AI behaviour) runs synchronously inside the tick. Networking, disk I/O, plugins and events are async on Tokio. CPU-heavy work such as chunk generation and lighting runs on Rayon.
- Chunk loading, world generation, lighting and saves live in `puffkin-world`.
- Puffkin deliberately differs from vanilla in a few places. The most important one is that the player's own movement is client authoritative. A change that is correct against the Java code can still break an assumption like that, so check how Puffkin already handles the thing you're touching.

### Goal

Puffkin is to become the ultimate Minecraft server for server hosts and network owners. We are both ourselves and use it for our own servers and networks: by creators, for creators. The [README](README.md#goal) lists what sets it apart: speed, next to no resources, scalability, integrations, custom content and tools for map makers. Let that decide what you build and how:

- **Build in what most hosts and networks need,** so that it works without a plugin, a second program or setup. The rest belongs into a plugin.
- **What nobody uses costs nothing.** Start threads, load data and download files only once something needs them. Java, for example, only starts when there is a plugin that needs it.
- **Think of many servers on one machine and of one full server.** A change that helps one of them should not make the other one worse. Measure both if it could.
- **Vanilla's behaviour is the default.** A faster way that players could notice is an option, like optimized redstone. The only exception is how descriptions of items look (`[item_text]`), because it changes nothing in the game.
- **Players join with the normal game.** Whatever a server adds has to reach unmodified clients, also older Java versions and Bedrock as far as they can show it.

## Layout

Crates live in `crates/` and are named after what they do (`puffkin-world` for chunks and generation, `puffkin-protocol` for packets, and so on). `crates/puffkin-core` is the server itself and `crates/puffkin` is the binary. `crates/puffkin-wasm-host` is the Wasm plugin host. The bindings it implements are generated in `crates/puffkin-plugin-bindings`, which builds next to the server instead of after it. The `crates/puffkin-wasm-link-*` crates add the largest interfaces to the linker, so that their code compiles at the same time as the host. `crates/puffkin-axiom` is the server side of the Axiom mod. `crates/puffkin-bedrock-skins` shows the skins of Bedrock players to Java players, in 3D to those with the mod Customizable Player Models. `crates/puffkin-schematics` reads schematic files and is `/schematic`. `crates/puffkin-updates` installs new releases. `client-mod/` is a Fabric mod for players that shows added blocks as real ones, and its jar is committed. `assets/` holds the extracted vanilla data and `tools/puffkin-codegen` turns it into `puffkin-data`. The server is GPL-3.0; the plugin crates have their own licenses (see Plugin API below).

The game's content is in crates on top of `puffkin-core`, so that a change to one block doesn't rebuild the server. Each may use the ones above it:

| Crate                                       | Holds                                                                  |
| :------------------------------------------ | :--------------------------------------------------------------------- |
| `puffkin-core`                              | World, tick, networking, players, plugins, block entities, other entities |
| `puffkin-mobs`                              | Mobs and their AI                                                      |
| `puffkin-items`                             | Item behaviours                                                        |
| `puffkin-blocks`                            | Block behaviours                                                       |
| `puffkin-commands`, `puffkin-builtin-tests` | Built-in commands, functions of the GameTests                          |
| `puffkin-content`                           | Hands all of it to the server, and has the tests that need all of it   |

- `puffkin-core` reaches the content only through `Content` in `content.rs`, the registries and traits like `Mob`. It never names a single mob, block behaviour or item behaviour. If it has to ask a certain mob for something, add a method to `Mob` or a trait to `entity/mob/role.rs`.
- Rules that core and a crate above it both need are in `block/common/`, `item/common/` and `entity/common/` of `puffkin-core`.
- Unit tests in `puffkin-core` run without any content: blocks and items do nothing, and mobs don't exist. A test that needs the real ones belongs into the crate that has them, or into `crates/puffkin-content/tests/server/`. Shared helpers are in `puffkin-test-support`.

Some directories have their own `AGENTS.md` with details for that area. Read it when you work there:

- `crates/puffkin-protocol/AGENTS.md`: adding and changing packets.
- `crates/puffkin-java-multiversion/AGENTS.md`: older Java clients.
- `crates/puffkin-world/AGENTS.md`: chunk loading, world generation and how to check it against vanilla.
- `tools/puffkin-codegen/AGENTS.md`: generators, regenerating and generated-file churn.

## Skills

Task-specific skills live in `.agents/skills/`. Always read `.agents/skills/puffkin-contributing/SKILL.md` first for any task in this repo, no exceptions, then read any domain skill that applies before changing code:

- `.agents/skills/puffkin-contributing/SKILL.md` covers common pitfalls, testing and review.
- `.agents/skills/puffkin-mob-parity/SKILL.md`: mob parity workflow, trackers (`references/tracker-format.md`), Brain/Goal AI, mounts and entity islands.
- `.agents/skills/puffkin-block-parity/SKILL.md`: block placement, survival, shape/neighbour updates, redstone, block entities and drops.
- `.agents/skills/puffkin-item-parity/SKILL.md`: item use paths, data components, hands, durability, dispensers and projectiles.

## Vanilla parity

Check gameplay changes against the matching vanilla version. Verify tick order, rounding and side effects.

Vanilla defines observable behavior and outcomes, not a required internal algorithm. A different implementation is acceptable when it preserves the relevant ordering, side effects and results.

### Getting the source

1. Get the version list from `https://piston-meta.mojang.com/mc/game/version_manifest_v2.json`, open the JSON for the target version, and download `downloads.server.url`.
2. The download is a bundler. The real server jar is inside it under `META-INF/versions/<version>/`.
3. Decompile the classes you need with [Vineflower](https://github.com/Vineflower/vineflower). The 26.x jars ship without obfuscation, so names are readable as-is. For older versions, apply Mojang's mappings from `downloads.server_mappings.url`.
4. Decompile only the packages you need (Vineflower's `-only=<package>`). Keep all of this outside the repo.

### Porting

- Start from the vanilla entry point and follow the whole call chain, including every override in the class hierarchy and whatever the base class later does with the fields you set. Porting only the top method is the most common way a port ends up "almost right".
- Look for implicit behaviour. A vanilla call can have side effects its Puffkin counterpart doesn't, such as loading a chunk on a block read. Code that depends on those side effects has to do them explicitly in Puffkin.
- Check ordering around early returns. If your port returns early (a cancel, a deflect, a dodge), list what the surrounding Puffkin function already did before that point (stats, cooldowns, events, sounds) and compare it with where vanilla does each one.
- Check what you delete. When you replace old code with a more faithful version, make sure nothing the old code did along the way gets lost. Vanilla often does that side effect in a different method, so matching the new method against vanilla doesn't prove the side effect is still there.
- Check who else calls the code you changed. Shared entity, world and networking code has many callers, and a fix that's right for one of them can change the others.
- Know what the client simulates. The client predicts some state itself, so sending the server's copy back to the same player fights the prediction. Check who vanilla actually sends each update to.
- Translate values, don't copy the numbers. Flags, levels and enums have Puffkin equivalents, and they don't always have the same numeric values as vanilla. Look up the Puffkin constant instead of pasting the Java literal.
- Check the current Puffkin implementation and related local work before duplicating a feature.

If you couldn't check part of a port against vanilla, say which part in the PR.

### Parity score

Every new feature has to aim for a high parity score, and so does every change to existing gameplay. The score is the share of scenarios and vanilla code that match in [the parity report](tools/parity/README.md#the-parity-report). [PARITY.md](PARITY.md) has the current numbers. The website shows them, together with [STATUS.md](STATUS.md). Update that one when a game version, mod or kind of plugin starts or stops working.

1. **Before you write code,** look up the vanilla classes you port in the report. It lists the scenarios that run them.
2. **Run those scenarios** with `tools/parity/soulshale.py` on the starting commit and on your change. `run --details` shows the first difference of each one, `repeat` compares two builds.
3. **Fix what differs.** Aim for a match in every tick on the "Everything" level, not only on "Gameplay". A scenario that matched before must still match.
4. **No scenario runs the code?** Add one to `tools/parity/situations`, and vanilla records what has to happen. Never take the expected values from Puffkin.
5. **In the PR,** give the number of matching scenarios before and after, and name every one that still differs with the reason.

Only leave out parity where Puffkin differs on purpose. Say so in the PR.

## Game data and constants

Block and item properties, entity dimensions, tags, recipes, loot tables, sounds and similar values come from `puffkin-data`, which is generated from the JSON in `assets/`. [tools/extractor](tools/extractor/README.md) writes the JSON from Mojang's official server jar, and the data packs come from the same jar. Hardcoded copies go stale on the next Minecraft update, which is why reviewers reject them.

- If the value is in `assets/` but not generated yet, extend `tools/puffkin-codegen` and regenerate.
- If a value is missing from `assets/`, add it to `tools/extractor` and extract the file again. Don't edit the JSON by hand: the parity report compares it with the jar.
- Values that vanilla hardcodes as `static final` constants in Java code stay as named Rust constants, using the Java name. Don't try to extract those.
- Don't guess engine values either, like a world height or a dimension's limits. Datapacks can change them, so read them from where the game defines them.

Regenerate with `cargo run --locked -p puffkin-codegen` and never edit `crates/puffkin-data/src/generated/` by hand.

## Where things get wired up

Paths are under `crates/`. Forgetting to register a new implementation is a common mistake, so copy the wiring of the closest existing example.

| Adding          | Example to follow                               | Register in                                                                                                        |
| :-------------- | :---------------------------------------------- | :----------------------------------------------------------------------------------------------------------------- |
| Block behaviour | `puffkin-blocks/src/dirt_path.rs`               | `lib.rs` and `registry.rs` next to it                                                                              |
| Block entity    | `puffkin-core/src/block/entities/campfire.rs`   | `block_entity_from_nbt()` in `mod.rs` next to it                                                                   |
| Item behaviour  | `puffkin-items/src/bucket.rs`                   | `default_registry()` in `lib.rs` next to it                                                                        |
| Mob             | `puffkin-mobs/src/mob/bat.rs`                   | `constructor()` in `puffkin-mobs/src/lib.rs`, spawn rules in `puffkin-core/src/world/spawner/natural_spawner.rs`   |
| Other entity    | `puffkin-core/src/entity/interaction.rs`        | `from_entity()` in `puffkin-core/src/entity/type.rs`                                                               |
| AI goal         | `puffkin-mobs/src/ai/goal/melee_attack.rs`      | `add_goal` / `add_target_goal` on `MobEntity`                                                                      |
| Command         | `puffkin-commands/src/time.rs`                  | `default_dispatcher()` in `lib.rs` next to it                                                                      |

Things that aren't obvious from the code:

- `BlockBehaviour`, `ItemBehaviour` and `Goal` methods are synchronous.
- `#[puffkin_block(...)]` generates `BlockMetadata`. Mobs get `EntityBase` and `NBTStorage` through blanket impls, so mob NBT goes in `mob_write_nbt` / `mob_read_nbt`.
- Data packs add blocks that work like one of the game. Ask with `block.works_like(&Block::CHEST)` instead of `==`, and set states of the block you got, not of the constant.
- A block entity's `write_internal()` already writes `id`, `x`, `y` and `z`. `write_nbt()` only writes its own fields.

## Mob AI and entity islands

Read [Mob AI in CONTRIBUTING.md](CONTRIBUTING.md#mob-ai) before changing goals, Brain behavior, navigation, controls or a mob's custom tick. Entities tick in parallel: reach reports decide who has to wait for whom, so that the result is the same as in list order. An incomplete report can change interaction order.

- Trace the target vanilla version's full behavior, including superclass and navigation/control overrides. Preserve goal priorities, control flags, interruption, lifecycle callbacks, tick cadence, cooldowns, target ordering and random decisions. Do not add a separate AI scheduler or movement loop.
- Keep gameplay changes in the synchronous tick. Respect navigator lock ownership and use the supplied `BrainTick` state in Brain callbacks rather than relocking the brain. Do not launch background tasks that mutate AI state after its turn.
- When implementing `Goal::tick_reach`, cover every callback path possible in the upcoming tick, including an inactive goal starting and an active one stopping. Entity/player searches and reads count as dependencies, but report them as reads (`searches`, `players`, `watched`), because only changes make others wait for each other. Report entity and player ranges, maximum navigation speed, possible block changes and retained remote references through `GoalReach`.
- Reach reporting must not consume randomness, select targets, update timers, invoke gameplay callbacks or mutate the world. An unaudited goal must return `None`. An empty report means no additional access, not unknown access. If the goal has an `idle_reach`, it must cover `tick_reach` while the goal does not run.
- Set `Mob::has_audited_tick()` to true only after auditing the species' own tick, custom AI and Brain behavior against `MobEntity::audited_reach`. Include movement, block access, spawns and remote effects. Revisit the audit when any of those change. A stopped goal may leave a faster route active; do not cancel it to simplify the bound unless vanilla does so.
- Neither narrow reach nor the finite conservative margins cover arbitrary new effects automatically. Extend the whole-mob model or use explicit dependency/global reach handling for effects outside those bounds. `changes_blocks` alone does not cover arbitrary distant writes.
- Preserve entity-query filtering, player inclusion and order. Use existing position, pose, size and index-aware bounds APIs so the spatial index stays current.
- Validate lifecycle transitions and reach boundaries with focused regressions that catch real bugs. Follow the contributor guide's real-client and comparable performance checks; state any unverified behavior instead of claiming full parity from compilation or unit tests.

## Plugin API

This section covers changes to the plugin API inside this repo. How to write a plugin is documented in `puffkin-plugin-api`, not here.

- **Mind the licenses.** The server is GPL-3.0, but `puffkin-plugin-api` and `puffkin-plugin-wit` are MIT OR Apache-2.0. Don't move or copy server code into those crates. Plugin authors depend on them under the permissive license.
- Treat WIT as a compatibility boundary. Prefer additive changes and document the impact on existing bindings. Keep Puffkin's own interfaces in this repository.
- **Change the layers together.** A WIT change also needs the host implementation for that API version (`crates/puffkin-wasm-host/`, with the bindings and the list of async imports in `crates/puffkin-plugin-bindings/`, and a new interface also in a `link_interfaces!` list), the SDK (`puffkin-plugin-api`) and sometimes the runtime (`puffkin-plugin-runtime`). Run `cargo run --locked -p puffkin-codegen -- wit` afterwards, because WIT data and packet mappings are generated. Breaking changes to the native plugin API bump `PLUGIN_API_VERSION` in `plugin/mod.rs`.
- **Converted Bukkit plugins use the WIT too.** `crates/puffkin-jar/java` is a Java library on top of it. When its test `whole_library_fits_the_interface` fails after a WIT change, adapt the library and run `crates/puffkin-jar/tools/build.sh`. Leave out what cannot behave as on Paper: a plugin that uses it then runs on Java.
- **Keep events working.** When you port gameplay that a plugin could want to observe or cancel, check whether an event for it already exists in `plugin/api/events/`. If it does, keep its contract: fire it at the same point existing callers do, fill in the same payload, and if it's cancellable, skip the effect when `cancelled()` returns true. Look at how the event is fired elsewhere before wiring it up. A port that skips an existing event silently breaks every plugin that relied on it.

## Code quality

Maintainers and CodeRabbit read every diff line by line, and they read ports next to the Java. The rules below are the things they keep flagging. Fixing them before handover saves a review round.

### Fit in with the code around you

- Copy the closest existing code in the same area: how it's registered, how it implements its traits, how it reaches world and entity APIs, how it handles errors and lays out imports. A second pattern for the same job is harder to maintain than a slightly imperfect one used everywhere.
- Keep vanilla names and recognizable method boundaries where they help source review. Prefer a named helper on the matching Puffkin type to inlining ported math. A different internal design is acceptable when the observable behavior remains equivalent.
- Names say what the thing is. Keep vanilla's names for ported concepts so they can be searched for in the Java.

### Don't repeat yourself

- Search for an existing helper before writing common math or lookups yourself. If the same logic appears twice, in your diff or already in the repo, pull it into one helper.
- Name magic numbers. If a number appears more than once, or a neighbouring file already has a name for it, use a constant. Constants ported from Java keep the Java name.

### Keep it as small as the task

- Don't add abstractions, config options, feature flags or traits for hypothetical future use. Three similar lines are fine. A helper called from one place usually isn't worth it unless vanilla has the same method. Vanilla parity comes before deduplication: if vanilla keeps two similar pieces of code in different methods, keeping them separate is fine. Deduplicate logic that really is the same thing.
- Don't add error handling or fallbacks for cases that can't happen. Validate at the boundaries: network input, files on disk, config, plugin calls.
- Handle `Result` and `Option` for real. Clippy denies `unwrap`, `expect`, `panic`, `todo!` and printing to stdout/stderr. Log with `tracing`. If you really need an exception, use a local `#[expect(..., reason = "...")]`.
- Don't block Tokio workers, because it stalls ticks for every player. CPU-heavy work goes to Rayon, and sync locks or `DashMap` guards are never held across `.await`.
- Bound lengths and allocations when parsing anything from the network or disk.
- Add no new clippy warnings. Some files already have warnings; you don't have to fix those, but don't add to them.

### Comments and text

- Comment only what the code can't say: a non-obvious vanilla quirk, why an order matters, which Java method a block mirrors. Usually one short line is enough. Invariants, safety requirements and ordering constraints can take more. Don't narrate what the next line does, and don't put doc prose on every item. Start a doc comment on a public item with one plain summary sentence, and add contract or safety details only when they're needed.
- Messages that server admins see follow the existing log lines: one short line saying what's wrong. Don't tell admins to flip an ignore or bypass setting to make a warning go away; people will do that instead of fixing the cause.
- Write concise commit messages and PR descriptions that reflect the actual diff.

### Commits

- Commit as the person you work for, as author and as committer. Claude sessions in the cloud start with Claude's own Git identity, and `--author` changes only the author, so set `user.name` and `user.email` before the first commit. Don't name the tool in commits or PR descriptions, also not as a co-author or with a session link. Jenkins rejects commits by Claude, because nobody can correct `main` afterwards.
- Use conventional commits with a scope, subject line only. Put details in the PR description, not in a commit body.
- The title of a pull request has the same form. It goes into the [release notes](CONTRIBUTING.md#releases) and decides the next version, because every passing build of `main` is a release.
- Features that need play testing land as ordered commits, one per stage, so each stage can be tested and reverted on its own.
- Fold fixes into the commit they belong to (amend or fixup and rebase before handover). Don't stack "fix review comments" commits on top. Only rewrite your own commits, and only before anyone else has them. Never rewrite or force push work you didn't create or a branch someone else uses.
- Check the working tree before you start. Uncommitted changes you didn't make belong to someone else, so don't discard, stash-and-forget, reformat or commit them.

### Read your own diff before handover

Read the diff the way a maintainer would. Check three things:

1. Added lines: each one is checked against vanilla, and there is no duplicated logic, no bare magic numbers and no clunky hand-rolled code.
2. Removed lines: compare with the starting revision and identify which behaviour was preserved, deliberately changed or lost.
3. Callers: for every shared function, field or trait method you changed, list the other callers and say what changes for each of them.

## Scope

Preserve unrelated work. Keep changes focused and avoid incidental lockfile or generated-file churn. Use the requested branch or base new work on Puffkin main. Check the starting commit before editing.

## Checking your work

In a new clone or worktree, run `python tools/build-cache/build_cache.py` before the first build. It copies the results of earlier builds, so that only your changes are compiled, and turns on multi-threaded checking. [Its README](tools/build-cache/README.md) has the details.

For Rust changes, check the affected crates and their dependents locally. For documentation or metadata, validate links, examples and file formats as applicable.

```bash
cargo fmt --check
cargo clippy -p <crate> --all-targets --all-features
cargo nextest run -p <crate> --no-tests=pass
typos
```

### Running the server yourself

Passing clippy and tests doesn't show that a gameplay change works. Run the server and exercise the change before you call it done:

- **Boot test.** Start the server in a scratch directory (`cargo run --manifest-path <repo>/Cargo.toml -p puffkin` from that directory, because the server writes config and world files into the working directory). Wait for the "done" line in the log. Send console commands over stdin to reach the feature. Stop it with `stop`. Then read the log for panics, errors and warnings your change added. Use debug builds: the release profile uses fat LTO and takes many times longer to build.
- **Loopback only.** Write the settings below to `puffkin.toml` in the scratch directory before the first start, whatever the binary is called. With the defaults the server listens on every interface, and Windows Firewall shows a popup for each new binary path. For Bedrock, set `address = "127.0.0.1:19132"` under `[networking.bedrock.nethernet]` instead of turning it off. Tests bind to `127.0.0.1` as well, and build WebRTC peers with `loopback_peer` from `puffkin-test-support`.

  ```toml
  [networking.java]
  address = "127.0.0.1:25565"
  [networking.bedrock]
  enabled = false
  ```

- **Bots.** Log a headless client in for anything that needs a player: movement, chunk loading, combat, inventories, packets. [Mineflayer](https://github.com/PrismarineJS/mineflayer) is scriptable and good for "walk here, use this item, check the block". [rust-mc-bot](https://github.com/Eoghanmc22/rust-mc-bot) is good for load tests with many players. Bot libraries often lag behind the newest protocol, so check which version the bot supports first. If no bot supports it, don't turn that into a side project: do the checks you can and identify remaining real-client checks.
- **Load and memory.** Compare two builds with [`puffkin-perf`](PROFILING.md#automated-runs). The website shows [Puffkin next to other servers](benchmarks/servers.md): run that again for Puffkin after a change that makes it clearly faster or slower. Compare the starting commit and candidate under matching conditions. Record server CPU, memory, tick health and delivered views. Repeat close results.
- **Counters over guesses.** When you're chasing a bug, add temporary counters or `tracing` output to prove the cause before changing code. Take the instrumentation out before committing.
- **Keep investigation tools out of the repo.** Bot scripts, one-off benchmark scripts and debug patches you used while working live outside the repository and don't go into the PR. A benchmark or test worth keeping goes into the existing benches or test suite instead, sized like its neighbours.

Rendering, sound, animations, GUIs and client prediction need a real client. Describe the steps, expected result and what was actually observed. Mark any untested behaviour explicitly.

### Tests

Add focused tests for regressions that existing checks would miss.

Write a test when:

- The code turns bytes into values or back: codecs, packet reading and writing, NBT, parsers. Round trips and malformed input are worth covering there. A round trip passes even when the encoder and decoder share the same mistake, so compare against known bytes from vanilla where you can.
- The logic is easy to break quietly and hard to see in-game: scheduling, caching, ordering, off-by-one boundaries.
- You're fixing a bug that a small test can reproduce. Check that the test fails without your fix. A regression test that passes on `main` proves nothing.
- You can compare against real vanilla output, like extracted data or chunk dumps.

Don't write tests that:

- Repeat the implementation. If the expected value in the test is computed with the same formula as the code, the test can't fail when the formula is wrong.
- Check constants, generated data or static tables against a copy of themselves.
- Only cover constructors, getters, setters, `Default`, derive output, or what the standard library and dependencies already guarantee.
- Check that removed code is gone, or cover code paths your change doesn't touch.
- Mock so much that nothing real is left to test.
- Duplicate an existing test with slightly different numbers.

Add or update a GameTest when a gameplay change can be meaningfully verified in a running test world. Use a simulated player when the test needs player actions. See [INTEGRATION_TESTING.md](INTEGRATION_TESTING.md) for how to write and run block based and function GameTests.

Every new or modified GameTest must pass with `--verify`, which repeats the test at each rotation. The only exception is a test whose behaviour depends on orientation, such as some rail tests. For these tests, document why the orientation matters and verify the test in its intended orientation.

Size new tests like the ones next to them: usually one focused test per behaviour, in the same place the module already keeps its tests. Scratch checks you wrote while working are for you. Delete them, unless one turns out to be a real regression test that fits the list above. When a change can't be tested meaningfully in code, say so and describe the boot, bot or in-game check you did instead.

### GameTests before a push

Before you push a change to `main` that can affect the running server, build it and run the GameTests that cover it. This includes Rust code, assets, generated data and dependencies. Jenkins runs all of them once in every build, but a failure there costs you a whole build, and Puffcube starts using every passing `main` build by itself. Skip them for changes that only touch docs, CI or development tools.

Pick the tests from your diff:

- **One block, item, mob or command:** run the tests that use it. Search the test names and the test code. A bug in hoppers also breaks `redstone_parity_impulse_sv_item_sorter`, for example, and only the code shows that it uses them.
- **Shared code:** run everything. This covers the tick, chunks, neighbour updates, common entity, inventory and loot code, generated data, the GameTest runner itself, and changes across several areas.
- **Not sure:** run everything. After the build, the full run takes about 20 seconds.

```bash
# Find the tests
ls assets/tests/datapacks/puffkin-unit-test/data/puffkin/test_instance | grep -i hopper
grep -rli hopper crates/puffkin-builtin-tests/src

# Run a selection, then everything
cargo run --locked --bin puffkin -- --tests "puffkin:*hopper*" --packs assets/tests/worldgen-datapacks
cargo run --locked --bin puffkin -- --tests --packs assets/tests/worldgen-datapacks
```

- Each run takes one name or `*` pattern, so use several runs for several patterns. Runs at the same time each need their own `--universe <folder>`, because a run replaces that folder.
- Keep `--packs`. It gives the tests an empty world. Without it the server generates terrain, which makes a full run many times slower.
- Don't add `--verify` to a group. It runs every test 400 times and is meant for tests you added or changed.
- Don't push while a required test fails. If you think the failure isn't yours, run the same test on the starting commit to find out.
- In your summary, name the patterns you ran, why you chose them, and the result. If no test covers the change, say so and add one where it makes sense.

### Performance

Use the same machine and build profile for both measurements. Separate prototype results from the exact build under review.

Find the cause and prove the gain with `puffkin-perf`. [PROFILING.md](PROFILING.md) explains the commands, the report and how to compare two builds. A result marked as not valid or inconclusive proves nothing.


## GitHub workflow

Work in the `ModLabsCC/puffkin` repository. Treat upstream as a read-only reference. Agents can implement, review, commit, push, manage issues and open PRs within the authorization given for the task. Respect branch protection and preserve commit signing.

Use the [PR template](.github/PULL_REQUEST_TEMPLATE.md) when opening a PR. Report what changed, checks performed, limitations and any compatibility impact. Do not claim a review, play test or recording that did not happen.
