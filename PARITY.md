# Vanilla parity status

Where the work on vanilla parity stands, how it is measured and what comes next. As of 2026-12-25, for Minecraft Java 26.4.1. The work is paused here.

## How it is measured

[Soulshale](https://github.com/hthoene/soulshale) (Apache-2.0) keeps recordings of a real vanilla server: 907 scenarios without a saved world, each with every block change, scheduled tick, entity, item, health value and inventory after every tick. We replay the same setup and actions on Puffkin and compare every tick. [tools/parity](tools/parity/README.md#soulshales-scenarios) explains the commands. The recordings stay in Soulshale's repository. The numbers here use its commit `7afe047eb17fe6fc0657e24a7785d0de122b76e0`.

About 855 of them run on Puffkin, and [the rest](#what-the-runner-cannot-do-yet) is not supported by our runner yet. A scenario only counts as a match if vanilla and Puffkin agree in every single tick.

| Matches in every tick | Before the work (2026-12-24) | Now |
| :-- | --: | --: |
| Everything, including position, motion and head turns | 69 | 194 |
| Gameplay: blocks, entities, items, health and inventory | 374 | 453 |
| Blocks | 657 | 703 |
| Entities that exist | 591 | 620 |
| Items | 797 | 796 |
| Health | 667 | 685 |
| Food, hands and inventory | 756 | 802 |
| Position | 342 | 344 |
| Motion | 164 | 389 |
| Head and body turns | 498 | 504 |

Two builds never give exactly the same numbers, because most of our random draws are not seeded yet. A difference of a few scenarios means nothing until `repeat` shows it in every run.

## What is done

| Pull request | Contents |
| :-- | :-- |
| 16 | Fluids, sponges, concrete powder, fences, a server hang while waiting for chunks |
| 17 | Blocks that affect an entity on its way, not only where it ends up |
| 18 | Fireworks, pistons, redstone update order, containers, templates |
| 19 | Order of the player's tick, the server's own copy of a player's movement, gliding, mace |

The last one follows vanilla's tick order: `ServerPlayer.tick` runs with the entities, then the block entities tick, entity changes are sent, and `ServerPlayer.doTick` comes last. Vanilla also moves its own copy of a player each tick and puts it back afterwards. That move decides whether the player stands on the ground, which mining speed, critical hits and magma blocks depend on.

## Random numbers

Most remaining differences are random draws. Vanilla's level, entities and random ticks each have their own seeded generator, and we call `rand::rng()` in about 950 places. Until that changes, mob movement, drop positions and spawns cannot match, and other bugs hide behind them. This needs its own pull request:

- One shared legacy random per world and per entity, returned by `World` and `EntityBase`, in place of `rand::rng()`.
- The recordings start the world's random and the `randValue` of random ticks from the world seed. The scenario's entities have their own `seed`. Every other entity takes the next `nextLong()` of a legacy random seeded with `entity_seed`, in the order of creation.
- `LavaFluid.getSpreadDelay` draws `nextInt(4)`, which we don't.

## Known bugs that are not random

- **Lightning:** a bolt hits an entity once, vanilla hits it at every flash. We always set it on fire for 8 seconds, vanilla's `thunderHit` counts the fire ticks up by one and only ignites at zero. The `LIGHTNING_STRIKE` game event is missing, and the advancement triggers fire at the wrong time.
- **Spawn protection** for breaking and placing blocks.
- **Sculk:** vibrations (`game_events_*`) and the sculk catalyst.
- **Damage and explosions:** falling anvils, the tick in which creepers and TNT minecarts explode, shields, the death effects Weaving and Oozing.
- **Breaking blocks:** the `block_drops` game rule for a delayed break, attributes on an instant break, infested stone.
- **Containers:** vanilla schedules a recheck every 5 ticks while a barrel, chest or ender chest is open.
- **Players:** pushes and water currents, riptide movement, the position in bed, a bed at the world border.
- **Items:** buckets at the world border, boats, a resting trident, projectiles hit by projectiles, `loot_set_components`.
- **Vehicles and leashes:** minecart pushes, dismounting a horse, leashes on fences.
- **Blocks:** scaffolding and leaves distances, turtle eggs, drops of double plants, furnace experience per recipe, comparators next to a container with unopened loot, a wire that loses its support.
- **Templates:** waterlogging and entities.
- **Storage:** `/data ... storage` is only kept in memory.

## What the runner cannot do yet

- The operations `lightning`, `throw_potion`, `force`, `unforce` and `restart`. Scenarios about falling blocks and fluids at the edge of loaded chunks need `force`.
- Scenarios with data packs, with vanilla's End generation, with experimental features or in hardcore. They are reported as errors.
- The packets a client got, which 46 recordings contain, and the player's velocity.

## Next steps

1. Lightning, with its operation in the runner.
2. The seeded random numbers.
3. Replay everything again and sort what is left.
4. Decide whether we build our game data from Mojang's server jar ourselves.
