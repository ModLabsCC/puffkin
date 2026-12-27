# Optimized redstone and a redstone tick rate

Status: directions decided on 2026-12-26, work started on 2026-12-27. Steps 1 to 5 of the [order of work](#order-of-work) are done, and the start argument of step 6. Names, numbers and details marked as proposed can still change.

## Intent

Redstone should cost far less than today, and servers should be able to run it faster than Minecraft does. Players who need the exact behaviour of vanilla keep it.

## Decided

1. There are two modes. **Vanilla** is the default and changes nothing. **Optimized** runs at the same speed as vanilla with a faster implementation.
2. Puffcube uses optimized by default.
3. A game rule changes the redstone tick rate. It only works in optimized mode.
4. A start argument hides that game rule, so Puffcube can tie it to a plan.
5. Pistons and hoppers speed up as well. That part can be switched off.

## What an admin sees

Proposed names:

| Where | Setting | Default | Meaning |
| --- | --- | --- | --- |
| `puffkin.toml`, `[world.redstone]` | `mode = "vanilla"` or `"optimized"` | `"vanilla"` | Counts after a restart |
| Game rule | `puffkin:redstone_tick_rate` | 20 | Redstone ticks per second, in the unit of `/tick rate`. 40 is twice as fast |
| Game rule | `puffkin:fast_pistons_and_hoppers` | `true` | Whether pistons, hoppers, droppers, dispensers and crafters follow the rate |
| Start argument | `--hide-redstone-tick-rate` | off | Both rules disappear and redstone runs at 20 |

- In vanilla mode both rules are hidden too, as if the argument was given.
- Hidden means everywhere: `/gamerule` with its suggestions, functions and command blocks, the management API and the Bukkit registry.
- **A hidden rule has no effect, but its saved value stays.** Otherwise a server could set the rate, lose the plan and keep the speed. When the rule comes back, so does the value.
- Rates below 20 are not part of the first version. The highest rate is set once there are measurements.

## Where we stand

256 torch clocks, no players, release build without LTO, average per game tick, on commit `e0858e920`. The two circuits are the same in both servers.

| | 15 dust and 1 repeater each | 20 repeaters and 4 dust each |
| --- | --- | --- |
| Puffkin | 19 to 24 ms, worst tick up to 203 ms | about 4 ms |
| Puffkin with a prototype that solves dust networks at once | about 5 ms, worst tick 14 to 17 ms | about 3.3 ms |
| [MCHPRS](https://github.com/MCHPR/MCHPRS), not compiled | 1.3 ms | 0.13 ms |
| MCHPRS, compiled | 0.004 ms | 0.001 ms |

MCHPRS supports far fewer blocks and no mobs, so this is not a contest between equals. What the numbers say about Puffkin:

- **Dust.** Each dust block that changes causes 42 neighbour updates, and the power of a line settles block by block. That is about 73,000 neighbour updates and 580,000 block reads per tick in the first circuit.
- **Light.** It took 2.5 to 3 ms per tick in both circuits, but part of that was the shadow of the test floor, which was still spreading. The scenes below wait until that is over.
- **Block reads.** Keeping the last chunks at hand saves about 15% on its own.
- **Order.** Solving a network at once changes the order of updates. One of 366 GameTests fails because of it, every time: `redstone_parity_t_flip_flop_dropper_hopper`.

The same circuits are now the workloads `dust` and `repeaters` of [`puffkin-perf`](../../../PROFILING.md#automated-runs). They run a real server with 4 players, and the clocks don't all switch in the same tick. On commit `31e8b0c08`, average per game tick in two runs each:

| | `dust` | `repeaters` |
| --- | --- | --- |
| Whole tick | 20.7 and 20.9 ms | 4.4 ms |
| Scheduled ticks, which is the redstone | 15.9 and 16.1 ms | 1.3 ms |
| Light | 2.2 and 2.3 ms | 0.7 ms |

- In `dust`, about two thirds of the redstone time goes into block reads, and most of that into finding and locking the chunk.
- One torch that turns on or off changes the light of up to 377 blocks. The sky light around it is checked as well, although it can't change.

Step 2 made both cheaper without changing a result. Dust reads the 25 blocks around it at once instead of one by one, and the light engine locks a chunk once per step instead of for every block. Compared with commit `31e8b0c08`, with both servers running at the same time:

| | `dust` | `repeaters` |
| --- | --- | --- |
| Scheduled ticks | 35 to 38% less | about 10% less |
| Light | about 50% less | about 40% less |

## Design

### Dust

In optimized mode, a dust block whose power changes starts one pass over its whole network:

1. Collect the connected dust, and which dust can power which.
2. Read the power that comes from outside, then spread it from strong to weak. Every dust gets its final power once.
3. Write the dust that changed.
4. Update the blocks around it, each once, in an order that does not depend on coordinates.

[Alternate Current](https://github.com/SpaceWalkerRS/alternate-current) (MIT) works like this and is the reference for the order of step 4. The entry point is `update_power_strength` in [redstone_wire.rs](../../../crates/puffkin-blocks/src/redstone/redstone_wire.rs). Vanilla mode keeps the code that is there.

This is built, in [wire_network.rs](../../../crates/puffkin-blocks/src/redstone/wire_network.rs). Compared with vanilla mode on the same build, two runs each on a quiet PC:

| | `dust` | `repeaters` |
| --- | --- | --- |
| Scheduled ticks | 11.2 and 15.0 ms, now 1.4 and 1.7 ms | 1.2 ms, now 0.7 and 0.8 ms |
| Whole tick, median | 16.7 and 21.7 ms, now 6.0 and 6.5 ms | 4.6 and 5.0 ms, now 4.5 and 4.6 ms |

All 366 GameTests pass in both modes, and all recorded vanilla scenarios with dust have the same result. The T flip-flop that failed with the prototype works, because blocks next to a dust are now updated before those further away.

What differs from vanilla mode:

- The order in which the blocks around a network are updated. Vanilla's depends on the coordinates, so a circuit that relies on it can behave differently.
- Blocks around a network get one update instead of up to dozens, and dust gets none from other dust of its network.

### Light and block reads

Both improve every mode and must not change any result. Light changes of one tick are already collected, so extra redstone steps in the same tick should not multiply them.

### Rows of repeaters

Machines made of rows of repeaters are common in tests, and big ones cost far more than the circuits above. 59 layers with a repeater on almost every block, which clocks keep switching on and off, brought the server down to 8 ticks per second. About 41,000 repeaters switched in every tick.

When a repeater switches, vanilla sends 12 updates to the blocks around it and around the one in front. In a row, only the update of the next repeater does something. [repeater_row.rs](../../../crates/puffkin-blocks/src/redstone/repeater_row.rs) reads the 20 blocks that decide this at once and leaves out the updates that do nothing. If one of the blocks is something it doesn't know, like dust, a comparator or an observer, the repeater goes the normal way. Results and order stay the same, so both modes use it. The test next to it compares both ways for 1,000 random setups.

A plugin that listens to `BlockPhysicsEvent` has to hear of every update, so then all repeaters go the normal way.

The rest of the time went into keeping track of things, which helps every machine:

- A thread that runs scheduled ticks remembers the chunks it looked at instead of finding and locking each one for every block.
- Scheduled ticks wait in groups with the same time and priority. A new one goes to the end of its group, where a heap had to move others.
- The questions "is a tick waiting here" and "did this block change" are one bit per block instead of an entry in a hash table.

Average length of a tick, with both servers running at the same time. Vanilla mode gives nearly the same numbers:

| Machine | Before | After |
| --- | --- | --- |
| `machine` in `puffkin-perf`, about 238,000 repeaters | 49.8 ms | 13.9 ms |
| The same with 112 instead of 64 blocks per side, about 740,000 repeaters | 117 and 123 ms, 8 ticks per second | 27 and 28 ms, 20 ticks per second |

### A clock for redstone

Scheduled ticks count from `tick_clock` in [level.rs](../../../crates/puffkin-world/src/level.rs). Optimized mode adds `redstone_clock` and a second queue in each chunk for redstone. A repeater then waits 2 redstone ticks, however long these are. Changing the rate needs no conversion of waiting ticks, and sand, leaves or bamboo keep the normal clock.

One world tick:

1. The normal tick runs as today and counts as one redstone tick. Due ticks of both queues are merged in vanilla's order. At rate 20 the dust is therefore the only difference to vanilla mode.
2. At higher rates, extra steps follow once every world had its normal tick, in [extra_steps.rs](../../../crates/puffkin-core/src/world/redstone/extra_steps.rs). Each one advances the redstone clock and runs the due redstone ticks. Unless `fast_pistons_and_hoppers` is off, it also runs block events, moving blocks and hoppers, in the order of a normal tick.

A counter gives the total number of steps in a tick, and the normal tick is the first of them. Each tick adds the rate to it and takes out 20 for every step. At 20 there is never an extra step, at 30 there is one in every second tick, and at 40 one in every tick. `/tick rate`, `/tick freeze` and `/tick step` keep working, because the counter follows the game tick.

What belongs to which clock:

| Clock | Blocks |
| --- | --- |
| Redstone | Dust, repeaters, comparators, torches, observers, lamps, buttons, target blocks |
| Redstone, unless `fast_pistons_and_hoppers` is off | Pistons, hoppers, droppers, dispensers, crafters |
| Normal | Everything else. Pressure plates, tripwire and detector rails watch entities, and sculk sensors wait for vibrations |

The group is a property of the block behaviour, not a list of names in the scheduler. `puffkin-world` does not know the behaviours, so `World` gives `Level` a table by block ID, which loading chunks need too.

### Things that use the game time

These have to use the redstone clock, or they go wrong at higher rates:

- Torches burn out after too many flips in a time window, `redstone_torch.rs`.
- A piston asks whether its moving block already ticked, `last_ticked` in `piston.rs`.
- A hopper asks whether its neighbour already ticked, `ticked_game_time` in `hopper.rs`.

### Pistons and hoppers

- **What clients see.** A client animates a moving block for two of its own ticks and works out itself which blocks a piston moves. In the extra steps of a tick, it hears of the first move of each piston. For all further ones it only gets the blocks as they are at the end of the tick. Before a client hears of a move, it gets every block that changed until then, because otherwise it would move the wrong ones.
- **Players.** The client moves its own player, so it only gets pushed by the moves it knows. A block that arrives before the animation is over is held back until then, or until a piston within reach moves. Without this, a block that rises under a player pushes them off to the side.
- **Entities** move 20 times a second. A fast piston can push the same one several times in between.
- **Items.** Droppers and dispensers only drop what is in them, so there is no limit for entities. They empty faster, and that is all.
- **Switched off.** With `fast_pistons_and_hoppers` off, contraptions that mix logic and pistons get out of step, because only the logic gets faster. A tick that already waits keeps its clock when the rule changes, and the next one uses the other clock.

Tried with a real client at 40, 100, 400 and 1000, next to the same scene at 20:

- Eight pistons on a repeater clock and on observer clocks, with single blocks, slime blocks and rows of twelve: after `/tick freeze`, the client has the same blocks as one that just loaded the chunks.
- A push upwards looks the same at every rate, and the player rides along. On a lift that goes up and down all the time, they ride along at 40. From 100 on, it turns around before the animation is over, and they fall off.
- A player in front of a piston or between a piston and walls gets pushed aside, never into a block.
- When a piston moves more than once per tick, its blocks can be invisible for a tick. The client has no way to show that.

### When the server cannot keep up

The world tick is one thread, so twice the rate costs about twice as much. Extra steps only run until 80% of the tick is over, counted from the start of the server's tick. Steps that do not fit are dropped, not saved for later. The first step always runs. `/tick sprint` has no limit, because it has no time to keep.

While the rate is above 20, `/tps` also shows the rate that was reached on average in the last 100 ticks. The same sound plays at most once per block in the extra steps of a tick.

Median length of a tick in three scenes. `dust` and `repeaters` have 256 clocks each, `redstone` has 256 observer clocks and 512 hoppers. A tick may take 50 ms:

| Rate | `dust` | `repeaters` | `redstone` |
| --- | --- | --- | --- |
| 20 | 7.0 ms | 5.0 ms | 4.7 ms |
| 40 | 7.7 ms | 6.1 ms | 5.4 ms |
| 100 | 12.5 ms | 8.6 ms | 7.3 ms |
| 200 | 17.7 ms | 10.0 ms | 10.8 ms |
| 1000 | 39.2 ms, about 530 reached | 26.6 ms | 32.0 ms |

With `fast_pistons_and_hoppers` off, `redstone` takes 5.9 ms at 100 and 17.8 ms at 1000. The game kept 20 ticks per second. Light costs about the same at 1000 as at 100, because it only runs once per tick.

### Game rules that vanilla does not have

`puffkin:redstone_tick_rate` takes 20 to 1000, and `puffkin:fast_pistons_and_hoppers` is on or off. `/gamerule` only knows them by their full IDs.

- `assets/game_rules.json` comes from Mojang's jar and is checked against it. Puffkin's own rules have their own list in [game_rules.rs](../../../tools/puffkin-codegen/src/game_rules.rs).
- `GameRule::all()` is in the order of vanilla's network IDs and has only vanilla's rules. The others are in `GameRule::own()`. Clients and plugins don't get them, but the management API does.
- They are saved in `data/puffkin/game_rules.dat`, so vanilla's file stays as vanilla writes it. A world that never changed one has no such file.
- `is_game_rule_enabled` says whether a rule exists. Both need optimized mode, and the start argument `--hide-redstone-tick-rate` removes them. A hidden rule has no effect, but its value stays in the save.

### Saved worlds and plugins

- Waiting ticks of both queues go into the chunk's normal `block_ticks`. A world can change between the modes and still opens in vanilla.
- `BlockPhysicsEvent` fires for each neighbour update, so plugins see fewer of them in optimized mode.

## Puffcube

- The agent writes `mode = "optimized"` for every server once its node has the agent of 2026-12-26 or newer. Puffkin ignores that setting until it knows it. **Merging the mode into Puffkin's `main` then switches these nodes over**, because Puffcube takes every passing build. Run its end-to-end test with the build of the pull request first.
- The agent starts every server with `--hide-redstone-tick-rate`, because plans are not built yet. A Puffkin build that doesn't know the argument logs a warning and runs.
- Owners can turn the optimized mode off in the panel, with the switch "Optimize redstone" on the page Settings. It is on by default. Turned off, the agent writes `mode = "vanilla"`, and the server has no tick rate to change either.
- Plus gets a highest rate of 200. Whoever wants more can run Puffkin themselves, where the limit stays at 1000. Puffkin can only hide the rule so far, so this needs a start argument for the highest rate once plans are built.
- With Plus, the panel needs a field for the rate. Its list of game rules only knows yes and no.

## Order of work

| Step | Result | Done when |
| --- | --- | --- |
| 1. Measure | Scenes with dust and repeaters in `puffkin-perf`, which has neither | Today's numbers can be repeated with one command |
| 2. Light and block reads | Less cost in every mode | All GameTests and parity scenarios are unchanged |
| 3. Optimized mode | The setting and the new dust | GameTests run in both modes, and every difference is listed with its reason |
| 4. Redstone tick rate | Clock, game rule, start argument, time limit | A repeater is twice as fast at 40, torches do not burn out, and a hidden rule has no effect |
| 5. Pistons and hoppers | They follow the rate, and the second game rule | Tried with a real client |
| 6. Puffcube | Start argument, later the plan and a field in the panel | Its end-to-end test passes |

Each step is its own pull request. Steps 1 to 3 already help without the rest.

Compiled circuits like in MCHPRS are left out on purpose. They only work for closed areas of supported blocks and have to be thrown away on every change. In a machine where every block switches all the time, clients still need every change, so compiling saves less than the table at the top suggests. They are worth a design of their own if steps 2 to 5 and the [rows of repeaters](#rows-of-repeaters) are not fast enough for the rates people want.
