# Contributing to Puffkin

Thank you for helping. Bug reports, ideas and tests with real players are as useful as code. The [goal of Puffkin](README.md#goal) says what fits in. Open an issue before you start on something large, so that we can say early whether it does.

ModLabsCC develops Puffkin entirely with AI. Agents can take a change from investigation through implementation, testing and review, and people are just as welcome to write one themselves. We evaluate each change on correctness, performance, compatibility and evidence. No separate authorship labels, model declarations or manual handoff are required.

## Workflow

1. Read [AGENTS.md](AGENTS.md) and the [Puffkin development skill](.agents/skills/puffkin-contributing/SKILL.md). Check the current branch and preserve unrelated edits.
2. Keep code, discussions and reports in the Puffkin repository, not in Pumpkin's. Use `origin/main` as the default base. [Upstream](UPSTREAM.md) is a reference for inherited code and comparative benchmarks.
3. Make focused changes. Use signed, scoped conventional commits. Agents only push, open a PR or update issues as authorized by their task. Follow repository permissions and branch protections.
4. Report what changed, how it was verified and which risks remain. Distinguish automated tests, bot sessions and real-client observations. Include relevant captures when available.
5. Pull requests from forks are welcome. Jenkins doesn't build them by itself, because their code would run on our build machine. A maintainer reads the whole change first and then pushes it to a branch here, where Jenkins checks it.

## Releases

Jenkins makes them, and nobody has to do anything. When a build of `main` has passed all tests, it signs the program and publishes it on [GitHub](https://github.com/ModLabsCC/puffkin/releases), together with the jar in [`client-mod`](client-mod/README.md). Changes that don't end up in one of the two, such as documentation, get no release. [`ci/release.py`](ci/release.py) has the details.

- **Version:** each release counts up the last number. A pull request with a `!` in its title, such as `feat(plugin)!: …`, counts up the middle one. Use it when people have to change something to update. To choose a version yourself, raise `version` in `Cargo.toml` and run `cargo update --workspace`. The part after the `+` is the Minecraft version for Java and Bedrock.
- **Release notes:** the titles of all pull requests of the types `feat`, `perf` and `fix`. So write a title that somebody who runs a server understands.
- **Difference to other builds:** releases have full link-time optimization. Pull requests don't, because it takes a lot longer.
- **Key:** the secret key is only on the build node, in `~/.puffkin/release.key`, and we keep a copy elsewhere. Servers only [install](README.md#updates) what is signed with it, and they know it by [`release.pub`](crates/puffkin/release.pub). To replace the key, first publish a release that has the new `release.pub` and is still signed with the old key.

## Coding guidelines

Use generated game data and preserve plugin events, cancellation, packet ordering and saved-world compatibility. Run formatting, Clippy and relevant tests for Rust changes. Validate links and structured files for documentation changes. Check the [release checklist](RELEASE_CHECKLIST.md) before making readiness claims.

For performance changes, compare two builds with [`puffkin-perf`](PROFILING.md#automated-runs). Include the revision, build profile, workload and baselines. Confirm clients received their full views and simulation stayed healthy.

- **Working with Tokio and Rayon:**
  When dealing with CPU-intensive tasks, it's recommended to utilize Rayon's thread pool (`rayon::spawn`), parallel iterators, or similar mechanisms instead of the Tokio runtime. However, it's crucial to avoid blocking the Tokio runtime on Rayon calls. Instead, use asynchronous methods like `tokio::sync::mpsc` to transfer data between the two runtimes. Refer to `puffkin_world::level::Level::fetch_chunks` for an example of this approach.

### Mob AI

Mob AI uses goals, selectors, navigation and movement controls, or the Brain's sensors, memories and behaviors. Start with the closest existing implementation and check the official source for the Minecraft version Puffkin targets, including superclass methods and navigation or control overrides. Preserve vanilla's behavior, ordering and side effects. The Rust implementation does not have to use the same internal design as Java.

#### Behavior and lifecycle

Register goals with the appropriate selector and preserve their priorities, control flags and interruption rules. Check all five lifecycle methods: `can_start`, `should_continue`, `start`, `tick` and `stop`. Target selection includes query order and tie-breaking, not just the final distance check.

Goal callbacks do not all run every server tick. Use `should_run_every_tick()`, `get_tick_count()` and `to_goal_ticks()` according to the goal's timing, and preserve cooldowns and random decisions. A stopped goal can leave navigation running; only stop the route if vanilla does so. Any remaining route and its speed still matter to movement and scheduling.

Use the existing navigation and controls to move, look and jump. Do not add a separate scheduler or movement loop inside a mob. Read attributes and game data through their existing APIs, follow [No Hardcoded Vanilla Values](#coding-guidelines), and keep existing plugin events working.

#### Entity island reach

Entities tick on several threads, with the same result as ticking them one after another in list order. For that, each entity waits for every earlier one that it can affect or that can affect it. Before a tick, the scheduler collects what each entity can read or change ([`entity_islands.rs`](crates/puffkin-core/src/world/entities/entity_islands.rs)) and puts them in order ([`tick_graph.rs`](crates/puffkin-core/src/world/entities/tick_graph.rs)). If an interaction is missing, two entities that depend on each other can tick at the same time. If a report covers too much, entities wait without a reason, and a crowd of them ticks on one thread again.

An *audited reach* uses bounds derived from the mob's reviewed behavior. Mobs without one use a broader conservative estimate, in which they can change everything around them. New AI can use that fallback until its access patterns have been checked. Debug builds log a warning when an entity reaches another one that its report leaves out.

For goals, [`Goal::tick_reach()`](crates/puffkin-core/src/entity/ai/goal/mod.rs) returns a `GoalReach` describing access during the upcoming entity tick. Include searches and reads, not just writes or attacks. Include callbacks that may run when an inactive goal starts or an active goal stops, as well as its normal `tick` callback.

| `GoalReach` field | What it must cover |
| --- | --- |
| `entities` | Distance from the mob's body within which it may change other entities. |
| `searches` | Distances within which it only looks for entities, with the types it looks for. |
| `hunts` | The same as multiples of the mob's follow range. |
| `players` | Distance within which it looks for players. |
| `speed`, `leap` | The highest speed modifier the goal may pass to navigation, and the speed it can jump off with. |
| `blocks` | Distance within which it reads blocks, besides looking for a path. |
| `changes_blocks` | Whether it may change blocks during the tick. This does not describe an arbitrary distant write location. |
| `attacks` | Whether it can hit a target that is in melee range and in sight. |
| `strikes_back`, `alerts_others` | Whether it goes after whoever hurts it, and whether others of its type do so too. |
| `links` | Entity and player IDs it may change regardless of distance, including retained references. |
| `watched` | Entity and player IDs it may only read regardless of distance. |

Several entities can read the same one at the same time, but whoever changes it has to wait for all of them. So report a read as a read. The exception is the velocity of an entity: others can push it while it is read. A goal that needs the velocity of another entity has to report it as a change.

Calculate the report from existing state. Reporting reach must not consume randomness, select targets, advance timers, invoke goal callbacks or change the world.

Leave `tick_reach()` returning `None` if the goal's reach has not been audited. The selector checks every registered goal, including inactive ones; a `None` result makes the mob use the conservative fallback. An empty `GoalReach` means no additional access, not unknown access.

Most goals of a mob are idle most of the time. If a goal reaches the same as long as it does not run, return that from `Goal::idle_reach()`, so that the scheduler has to work it out only once per mob. Use `IdleReach::unless()` if it reaches further in a certain state of the mob, like while it has a target. The goal is asked as usual then. When you change `tick_reach()`, check that `idle_reach()` still fits.

Two more shortcuts keep the server from loading a goal or behavior that has nothing to do. Reading them from memory takes longer than running them:

- `Goal::start_condition()` names a state of the mob without which `can_start()` returns `false`. Only return one if `can_start()` then does nothing else, not even draw a random number.
- `BehaviorControl::entry_conditions()` lists the memories without which `try_start()` returns `false`. They are read once, when the behavior is added to the brain, and must not change afterwards.

Return true from `Mob::has_audited_tick()` only after checking the species' own tick code against [`MobEntity::audited_reach`](crates/puffkin-core/src/entity/mob/mod.rs). That includes custom AI and Brain callbacks, movement, block reads and writes, spawns and remote interactions. Check it again when those behaviors change. Implementing `GoalReach` only covers the goal's contribution. `Mob::custom_ai_reach()` adds what a brain or other AI of the species can reach.

`MobEntity::audited_reach` includes common movement and active-route information. If a new behavior can access state outside those bounds, extend the calculation before marking it audited. The conservative fallback also has finite margins. Effects outside them, such as long-range explosions, teleports or chained block updates, need explicit dependency or global reach handling. An effect that reaches too far to plan for, like calling zombie reinforcements, can run after all entities with `tick_graph::postpone()` if nothing else in the tick depends on it. Setting `changes_blocks` alone does not describe a distant write location.

An audited mob also uses the conservative fallback in a tick in which it can hit its target. `Mob::prey()` says whom a mob attacks then, so that the scheduler doesn't expect it to throw everybody around it.

#### State ownership and queries

AI runs synchronously inside the entity tick. Do not launch independent Tokio or Rayon tasks that mutate it after its scheduled turn. While holding a navigator guard, do not call a helper that locks the navigator again. Brain sensors and behaviors use the supplied `BrainTick` state; calling `MobEntity::with_brain` from them would lock the same brain again. Never hold synchronous guards across `.await`.

Use the existing world entity-query APIs. When replacing a query, preserve whether it includes players, its exact filtering and its result order. Unordered iteration can change which target wins a tie. Move entities through `Entity::set_pos` and the existing pose, size and index-aware bounding-box APIs so position, bounds and spatial-index membership stay consistent.

#### Validation

Test the transitions the behavior supports: starting, stopping, interruption, target loss, age changes and retained navigation. Add focused regressions for subtle lifecycle, ordering or reach bugs, and check that a bug regression fails without its fix. For audited behavior, verify that actual accesses and movement stay inside the reported reach through those transitions. Repeating the reach formula in a test does not verify the bound.

Run the affected package checks, boot the server, and test visible behavior with a real client. Report remaining gaps and include recordings when useful.

For performance claims, compare the same build profile and scenario before and after. Keep the population, seed, view distance, player position and warmup consistent. Choose relevant cases from small populations, dense and spread groups, mixed mob types, and spawn/remove churn. Wait for the fixture to settle, and discard runs affected by unrelated machine load.

##### Function tests

When you change gameplay behavior, a function test can set up a small world and check the result automatically. See [Integration testing](INTEGRATION_TESTING.md) to add one.
