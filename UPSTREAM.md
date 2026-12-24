# Upstream record

Puffkin, called Blazekin until 2026-12-24, is a hard fork of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin). Nothing is merged from Pumpkin any more, and there is no `upstream` remote. This file records the last state both projects shared: the last Pumpkin commit, the pull requests Puffkin took over, and what it left behind. It describes 2026-12-24 and is not updated for later Pumpkin changes.

Our crates were called `pumpkin-*` until the same day. A Pumpkin commit that touches `crates/pumpkin-world` belongs in `crates/puffkin-world` here, and so on for every crate, tool and skill. Names that still say Pumpkin are Minecraft's own block and items, and credits and links to the project. Servers from before the renaming are moved over once at their start by `crates/puffkin/src/former_names.rs`, which will be removed after our test servers have started with it.

## Where we left off

| | Commit | Date |
| :-- | :-- | :-- |
| Puffkin started from | [`c0763a5a3c7e804148ee133fef6ce48b6b2dc11c`](https://github.com/Pumpkin-MC/Pumpkin/commit/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c) | 2026-12-22 |
| **Last Pumpkin commit merged** | [`67a5f7408ebb43da3e7695bf2e9dbd81e1a73f3a`](https://github.com/Pumpkin-MC/Pumpkin/commit/67a5f7408ebb43da3e7695bf2e9dbd81e1a73f3a), `fix(datapack): join mcfunction lines ending in backslash` | 2026-12-23 |
| Merged into Puffkin by | `5573bdf2a9ce40119545cc9af9ca86dde9ec8bc9` | 2026-12-23 |
| On our `main` since | `8dd31217f835041193ed21a4bbab010abd8c3eaf` (Puffkin pull request 4) | 2026-12-24 |

The whole Pumpkin history up to that commit is part of ours, so authors and licenses stay traceable without the Pumpkin repository.

Pumpkin had 240 open pull requests at 2026-12-23 19:57 UTC, the newest being 5358. All counts and pull request versions below come from that moment:

| Open pull requests | Count |
| :-- | --: |
| [Ported](#ported-pull-requests) | 127 |
| [Reviewed and not ported](#reviewed-and-not-ported) | 20 |
| [Not reviewed in detail](#not-reviewed-in-detail) | 93 |

Two useful commands:

```sh
# Find the port of one pull request
git log --grep "upstream PR 5005)"

# List everything Puffkin added after the last Pumpkin commit
git log --no-merges 67a5f7408..main
```

## Merged with Pumpkin's master

Pumpkin merged these 14 pull requests between our starting point and the last merged commit. Everything older was already in the starting point.

| Pull request | Title | Author | Pumpkin commit |
| --: | :-- | :-- | :-- |
| [5326](https://github.com/Pumpkin-MC/Pumpkin/pull/5326) | fix(block): correct conduit waterlogging and resume deferred frame scans | Megalith | `0f2b4d0c0` |
| [5327](https://github.com/Pumpkin-MC/Pumpkin/pull/5327) | fix(block): match vanilla command block execution, editing and persistence | Megalith | `9dc53b7d5` |
| [5331](https://github.com/Pumpkin-MC/Pumpkin/pull/5331) | fix(portal): match vanilla End portal and gateway behavior | Megalith | `293d98f1d` |
| [5335](https://github.com/Pumpkin-MC/Pumpkin/pull/5335) | fix(block): match vanilla banner placement, components, drops and map markers | Megalith | `daf6bdd8f` |
| [5336](https://github.com/Pumpkin-MC/Pumpkin/pull/5336) | refactor(world): split the world module into folders (move-only, part 1) | Zinedin Polic | `486247a9d` |
| [5340](https://github.com/Pumpkin-MC/Pumpkin/pull/5340) | fix(block): match vanilla skull placement, head components and dispenser behavior | Megalith | `f51a0c05e` |
| [5341](https://github.com/Pumpkin-MC/Pumpkin/pull/5341) | fix(block): match vanilla sign placement, editing and text components | Megalith | `dbb7a383f` |
| [5323](https://github.com/Pumpkin-MC/Pumpkin/pull/5323) | fix(net): accept a finished dig that resumes after an abort | Bloody Peace Keeper | `1e8662415` |
| [5344](https://github.com/Pumpkin-MC/Pumpkin/pull/5344) | fix(block): match vanilla spawner behavior, spawn data and experience drops | Megalith | `80104db70` |
| [5345](https://github.com/Pumpkin-MC/Pumpkin/pull/5345) | fix(block): match vanilla trial spawner activation, mob spawning and rewards | Megalith | `782b55bc5` |
| [4641](https://github.com/Pumpkin-MC/Pumpkin/pull/4641) | fix(wasm): avoid double deletion of guest-owned resources | Noël Hagestein | `677b03a1c` |
| [5349](https://github.com/Pumpkin-MC/Pumpkin/pull/5349) | feat(console): Add ASCII art that was wanted in a poll | Kyle Davis | `dfee23ca5` |
| [5347](https://github.com/Pumpkin-MC/Pumpkin/pull/5347) | fix(block): match vanilla brushing for suspicious sand and gravel | Megalith | `37c8488d3` |
| [4795](https://github.com/Pumpkin-MC/Pumpkin/pull/4795) | fix(datapack): join mcfunction lines ending in backslash | Ewan Croft | `67a5f7408` |

Puffkin does not print the console art from 5349.

## Ported pull requests

These were still open in Pumpkin. Each one is a single commit here with its original author and `(upstream PR <number>)` in the subject. "Version" is the head commit of the pull request that we ported; later changes to it are not included. The line counts show how close a port is to the original. Many differ because they were corrected against vanilla or fitted to our code.

| Pull request | Title | Author | Version | Our commit | Lines there | Lines here |
| --: | :-- | :-- | :-- | :-- | --: | --: |
| [3075](https://github.com/Pumpkin-MC/Pumpkin/pull/3075) | feat(world): safe spawn position check for player join and respawn | Q2297045667 | `4ab20ff0b` | `dc4702f22` | +776 −75 | +177 −220 |
| [3245](https://github.com/Pumpkin-MC/Pumpkin/pull/3245) | fix: release closed and abandoned NetherNet sessions | nobuildersnotools | `82e9d5f82` | `70f9854ea` | +177 −28 | +133 −33 |
| [3394](https://github.com/Pumpkin-MC/Pumpkin/pull/3394) | fix: defer datapack load functions until the next game tick | JulesB40 | `77c297946` | `28bed5a82` | +17 −17 | +18 −20 |
| [3432](https://github.com/Pumpkin-MC/Pumpkin/pull/3432) | fix(player): announce advancements across dimensions and fix signed chat cache order | JulesB40 | `0b865074c` | `1ea83cf77` | +45 −21 | +45 −21 |
| [3656](https://github.com/Pumpkin-MC/Pumpkin/pull/3656) | fix(block): emit container_open/container_close game events | creeperkatze | `885063137` | `cd888848c` | +23 −8 | +10 −2 |
| [3744](https://github.com/Pumpkin-MC/Pumpkin/pull/3744) | fix(entity): validate spectator camera targets like vanilla | Q2297045667 | `5c7e0e217` | `182417413` | +74 −8 | +32 −34 |
| [3810](https://github.com/Pumpkin-MC/Pumpkin/pull/3810) | feat(item): place scaffolding like vanilla | tom-devv | `4aecb38df` | `a80042d0d` | +375 −64 | +393 −98 |
| [3843](https://github.com/Pumpkin-MC/Pumpkin/pull/3843) | fix(block): avoid double press sound on buttons | meaningg | `274545e29` | `46d649360` | +10 −3 | +20 −8 |
| [3853](https://github.com/Pumpkin-MC/Pumpkin/pull/3853) | fix(entity): apply hurt cooldown to void damage | Kron5620 | `1f8e8470a` | `b0aacda54` | +2 −4 | +17 −9 |
| [3894](https://github.com/Pumpkin-MC/Pumpkin/pull/3894) | fix(data): parse SNBT custom model data numbers | ToffyMTA | `83a07e632` | `b02acd841` | +94 −3 | +44 −3 |
| [3913](https://github.com/Pumpkin-MC/Pumpkin/pull/3913) | fix(query): derive the challenge token and handle datagrams inline | WhiteProject1 | `e77443fa4` | `e687a2faa` | +73 −54 | +89 −77 |
| [3925](https://github.com/Pumpkin-MC/Pumpkin/pull/3925) | fix(plugin): correct BlockFromTo positions and fluid type | meaningg | `2fd6f201b` | `05b589f91` | +47 −15 | +16 −16 |
| [3991](https://github.com/Pumpkin-MC/Pumpkin/pull/3991) | fix(auth): escape the username in authentication URLs | WhiteProject1 | `0bdd6995b` | `6b97b9408` | +54 −3 | +32 −3 |
| [3992](https://github.com/Pumpkin-MC/Pumpkin/pull/3992) | fix(protocol): grow the payload buffer as bytes arrive instead of reserving the declared length | WhiteProject1 | `5d5e85109` | `89828837a` | +8 −1 | +35 −4 |
| [3993](https://github.com/Pumpkin-MC/Pumpkin/pull/3993) | fix(world): cap how much a chunk may decompress to | WhiteProject1 | `c18f1899f` | `e6731323c` | +62 −13 | +15 −5 |
| [3995](https://github.com/Pumpkin-MC/Pumpkin/pull/3995) | fix(server): keep a Rayon worker panic from aborting the process | WhiteProject1 | `8047ea7ba` | `819f6419d` | +38 −1 | +18 −1 |
| [4000](https://github.com/Pumpkin-MC/Pumpkin/pull/4000) | fix(command): cut the error context on character boundaries | WhiteProject1 | `c30d21615` | `dac0b2670` | +8 −3 | +8 −3 |
| [4001](https://github.com/Pumpkin-MC/Pumpkin/pull/4001) | fix(bedrock): cap a reassembled NetherNet packet at the maximum packet size | WhiteProject1 | `33920b10d` | `6117eaab1` | +7 −0 | +7 −0 |
| [4003](https://github.com/Pumpkin-MC/Pumpkin/pull/4003) | fix(command): bound how deeply SNBT may nest | WhiteProject1 | `668070897` | `2a869a8ca` | +25 −0 | +66 −46 |
| [4010](https://github.com/Pumpkin-MC/Pumpkin/pull/4010) | feat(world): support scheduled tick delays longer than 255 ticks | alastairWH | `33ee81dbd` | `e98b73250` | +200 −74 | +28 −18 |
| [4022](https://github.com/Pumpkin-MC/Pumpkin/pull/4022) | fix(fluid): treat bubble columns, kelp and seagrass as water sources | George7231 | `4f8fec5a1` | `70f32de97` | +33 −72 | +33 −72 |
| [4026](https://github.com/Pumpkin-MC/Pumpkin/pull/4026) | fix(piston): make sticky piston retracts match vanilla | TheDarkSword | `10dc7715d` | `2e9b88d0d` | +84 −36 | +32 −22 |
| [4047](https://github.com/Pumpkin-MC/Pumpkin/pull/4047) | fix(piston): stop moving pistons from desyncing clients and losing blocks | TheDarkSword | `5c69daebf` | `c82122b05` | +134 −28 | +157 −49 |
| [4056](https://github.com/Pumpkin-MC/Pumpkin/pull/4056) | fix(bedrock): bounds-check hotbar slot ids in item stack requests | WhiteProject1 | `3a6aa0323` | `c0aeb7d78` | +41 −8 | +27 −19 |
| [4060](https://github.com/Pumpkin-MC/Pumpkin/pull/4060) | fix(server): make the duplicate-login and max-players checks atomic with the join | WhiteProject1 | `0675f638e` | `52341c4b9` | +43 −0 | +131 −32 |
| [4066](https://github.com/Pumpkin-MC/Pumpkin/pull/4066) | fix(command): cap /give at 100 stacks like vanilla | WhiteProject1 | `170f367e8` | `1c51581df` | +22 −1 | +29 −19 |
| [4068](https://github.com/Pumpkin-MC/Pumpkin/pull/4068) | fix(inventory): close block containers that are no longer in reach | WhiteProject1 | `205aa9832` | `a2fff73a0` | +14 −2 | +29 −2 |
| [4114](https://github.com/Pumpkin-MC/Pumpkin/pull/4114) | fix(fluid): decide what fluids replace with the washed_away_by_fluids tag | SplashGG | `6d0a8d495` | `761bcd05f` | +75 −74 | +48 −0 |
| [4118](https://github.com/Pumpkin-MC/Pumpkin/pull/4118) | fix(inventory): stop the throw loop when a take is empty | ida64 | `afd56f6f0` | `fd288d4be` | +159 −18 | +60 −15 |
| [4151](https://github.com/Pumpkin-MC/Pumpkin/pull/4151) | fix(plugin): call event handlers in priority order | mfrischbutter | `95685cafe` | `7642fe51f` | +49 −9 | +50 −4 |
| [4152](https://github.com/Pumpkin-MC/Pumpkin/pull/4152) | fix(item): fire bucket events before the world changes and honor cancelling | mfrischbutter | `ccf671c34` | `81f48d85b` | +98 −40 | +6 −6 |
| [4330](https://github.com/Pumpkin-MC/Pumpkin/pull/4330) | fix(command): replace translation keys the 26.3 client removed | wsuites | `47380e751` | `b1651bfc0` | +51 −32 | +82 −82 |
| [4332](https://github.com/Pumpkin-MC/Pumpkin/pull/4332) | fix(world): write loaded entity chunks on autosave and save-all | wsuites | `c044faaa7` | `a9b625750` | +37 −1 | +87 −66 |
| [4333](https://github.com/Pumpkin-MC/Pumpkin/pull/4333) | fix(command): expose player SelectedItem in entity NBT | wsuites | `ed17c4d2d` | `8a66c5679` | +19 −6 | +2 −3 |
| [4351](https://github.com/Pumpkin-MC/Pumpkin/pull/4351) | fix(item): keep stacks with unknown components and default consumable fields | wsuites | `912611de5` | `5f75ceaf1` | +31 −13 | +33 −13 |
| [4371](https://github.com/Pumpkin-MC/Pumpkin/pull/4371) | feat(command): support execute store bossbar and data targets | wsuites | `a4f298b42` | `68cd75f00` | +778 −36 | +702 −35 |
| [4375](https://github.com/Pumpkin-MC/Pumpkin/pull/4375) | feat(command): support execute if/unless predicate with inline entity and item predicates | wsuites | `29d73803b` | `64a2dc22d` | +451 −0 | +279 −62 |
| [4377](https://github.com/Pumpkin-MC/Pumpkin/pull/4377) | feat(command): support function macros, function with and return | wsuites | `22f52842e` | `f4cf5bb9b` | +1094 −63 | +936 −139 |
| [4391](https://github.com/Pumpkin-MC/Pumpkin/pull/4391) | fix(entity): roll spawn equipment only when a mob is finalized, not on every load | Tertosie21 | `84c36a4f5` | `2d0fd0954` | +80 −52 | +74 −96 |
| [4426](https://github.com/Pumpkin-MC/Pumpkin/pull/4426) | fix(wasm): prevent command callback panics on simulation threads | Neol3108 | `915b9a7fd` | `1651c33ce` | +146 −104 | +132 −120 |
| [4445](https://github.com/Pumpkin-MC/Pumpkin/pull/4445) | fix(world): honor disabled dimensions across world access | Q2297045667 | `01180f74a` | `4dba3db61` | +211 −35 | +82 −22 |
| [4488](https://github.com/Pumpkin-MC/Pumpkin/pull/4488) | fix(world): stop chunk read errors from overwriting stored chunks | gavrh | `088529284` | `1bb890872` | +195 −18 | +213 −18 |
| [4489](https://github.com/Pumpkin-MC/Pumpkin/pull/4489) | fix(block): omit container inventories from block entity payloads | gavrh | `8cd065b90` | `b2302c7e5` | +191 −3 | +165 −11 |
| [4501](https://github.com/Pumpkin-MC/Pumpkin/pull/4501) | fix(player): honor the immediate_respawn gamerule | gavrh | `5e1aadcf4` | `df2e106c6` | +3044 −523 | +110 −27 |
| [4519](https://github.com/Pumpkin-MC/Pumpkin/pull/4519) | fix(plugin): fire PlayerSpawnLocationEvent on join (#4331) | WooChuck-dev | `dfdf92b35` | `f10abd62f` | +35 −0 | +38 −8 |
| [4525](https://github.com/Pumpkin-MC/Pumpkin/pull/4525) | fix(block): send stonecutter recipes and return input on close (#4458) | WooChuck-dev | `c2d2d3c97` | `91c0348b5` | +418 −86 | +315 −45 |
| [4534](https://github.com/Pumpkin-MC/Pumpkin/pull/4534) | fix(nbt): require compound end tags when reading and skipping | LZJ-I | `477c40699` | `e848d9e7c` | +83 −12 | +85 −26 |
| [4591](https://github.com/Pumpkin-MC/Pumpkin/pull/4591) | fix(command): fix /data modify insert and source parsing | PhotoDotPi | `c38c8036f` | `36a18f701` | +224 −105 | +96 −66 |
| [4613](https://github.com/Pumpkin-MC/Pumpkin/pull/4613) | fix(server): save whitelist on and off to pumpkin.toml | Arthur-G | `39fcf108e` | `073133bb8` | +140 −1 | +80 −17 |
| [4671](https://github.com/Pumpkin-MC/Pumpkin/pull/4671) | feat(block): use extracted block set and wood type data | gavrh | `27c4674fb` | `16f8acdcb` | +3606 −120 | +3445 −130 |
| [4715](https://github.com/Pumpkin-MC/Pumpkin/pull/4715) | perf(world): update the entity index in place and batch entity list copies | 0xN0x | `df6d3c3a9` | `072dd6f6a` | +886 −107 | +739 −127 |
| [4728](https://github.com/Pumpkin-MC/Pumpkin/pull/4728) | fix(piston): give moving blocks their collision shape | 0xN0x | `a6729ad9d` | `f112dd62d` | +465 −10 | +45 −2 |
| [4731](https://github.com/Pumpkin-MC/Pumpkin/pull/4731) | fix(player): make hide-player/show-player remove and re-spawn the target | wiktor-jozwiak | `48542146c` | `e0b50375b` | +173 −11 | +66 −6 |
| [4797](https://github.com/Pumpkin-MC/Pumpkin/pull/4797) | fix(nbt): escape strings in SNBT output | MrChiev | `1099c72ad` | `0dd29838a` | +35 −2 | +51 −5 |
| [4799](https://github.com/Pumpkin-MC/Pumpkin/pull/4799) | feat(armor-stand): implement equipment interactions and fire damage to armor stands | GALHAKPRO988 | `faabe154b` | `4fecf4d6a` | +552 −21 | +359 −36 |
| [4824](https://github.com/Pumpkin-MC/Pumpkin/pull/4824) | fix(enchantments): allow enchanting plain books | MrChiev | `35c341a74` | `a072ba818` | +369 −6 | +307 −13 |
| [4826](https://github.com/Pumpkin-MC/Pumpkin/pull/4826) | fix(entity): a passenger's chunk view follows its vehicle | TheCalypso | `a75e97989` | `35ffea127` | +136 −0 | +136 −0 |
| [4833](https://github.com/Pumpkin-MC/Pumpkin/pull/4833) | fix(command): match vanilla /xp add for negative amounts | NielsMooren | `f266d0a0a` | `7e4b79dc1` | +53 −14 | +51 −14 |
| [4835](https://github.com/Pumpkin-MC/Pumpkin/pull/4835) | fix(datapack): accept context number providers in villager trades | NielsMooren | `66bdd2381` | `aec32a66d` | +1183 −119 | +1184 −119 |
| [4852](https://github.com/Pumpkin-MC/Pumpkin/pull/4852) | feat(entity): add experience orb physics interactions with lava and water | nk0073 | `a08c2a9fa` | `75e8c50d4` | +63 −8 | +77 −12 |
| [4856](https://github.com/Pumpkin-MC/Pumpkin/pull/4856) | fix(command): respect heightmap and min_y in execute positioned over | ashishdhillon | `b68819d22` | `6cdebe90f` | +127 −2 | +185 −26 |
| [4867](https://github.com/Pumpkin-MC/Pumpkin/pull/4867) | fix(plugin): expose player and item edits in BlockDropItemEvent | MMRyanSheep | `3b6c1d5ae` | `ac7bf4b09` | +46 −21 | +50 −18 |
| [4885](https://github.com/Pumpkin-MC/Pumpkin/pull/4885) | fix(block): allow rails on rigid top faces like hoppers | JonathanLStoff | `3a5c1596e` | `1b68a737e` | +45 −3 | +46 −5 |
| [4919](https://github.com/Pumpkin-MC/Pumpkin/pull/4919) | Port vault behavior and fix rewards and key statistics | FJKiXfaR | `4e544addb` | `e03553d28` | +732 −69 | +715 −147 |
| [4920](https://github.com/Pumpkin-MC/Pumpkin/pull/4920) | Fix entity raising on farmland and dirt path conversion to dirt | FJKiXfaR | `fba7d76e6` | `6c7a3a24f` | +136 −22 | +120 −50 |
| [4929](https://github.com/Pumpkin-MC/Pumpkin/pull/4929) | fix(inventory): roll extra enchanting table enchantments against the … | mateusrovedaa | `fa20b7921` | `7e3e9a003` | +1 −1 | +1 −1 |
| [4933](https://github.com/Pumpkin-MC/Pumpkin/pull/4933) | fix(entity): clear on_ground when an entity moves by zero | WinTone01 | `54a87ab9e` | `f0a5277f6` | +20 −4 | +22 −4 |
| [4947](https://github.com/Pumpkin-MC/Pumpkin/pull/4947) | fix(entity): limit saved health to the maximum health | Migno | `360b467e6` | `a1b68048d` | +18 −1 | +18 −1 |
| [4952](https://github.com/Pumpkin-MC/Pumpkin/pull/4952) | fix(world): send the new world's clock when a player changes world | TheCalypso | `3a32be144` | `80f40a666` | +39 −0 | +73 −34 |
| [4960](https://github.com/Pumpkin-MC/Pumpkin/pull/4960) | fix(world): keep the last good player data file when a save fails | dBerkeTurkmen | `98ed3f06d` | `10b263554` | +185 −57 | +213 −62 |
| [5005](https://github.com/Pumpkin-MC/Pumpkin/pull/5005) | feat(data): resolve data pack tags like vanilla and use them everywhere | zinedinp | `f61040dab` | `666ef8fe5` | +12066 −2954 | +12210 −3200 |
| [5015](https://github.com/Pumpkin-MC/Pumpkin/pull/5015) | fix(worldgen): make liquids placed during chunk generation start flowing | leonpwd | `539a86bb8` | `fcf30a50a` | +119 −21 | +140 −28 |
| [5021](https://github.com/Pumpkin-MC/Pumpkin/pull/5021) | fix(entity): sync the consumed hand slot after finishing item use | NielsMooren | `995b42332` | `0ebaa8c3c` | +144 −68 | +144 −68 |
| [5022](https://github.com/Pumpkin-MC/Pumpkin/pull/5022) | fix(data): hide data components on empty item stacks | NielsMooren | `f353635ad` | `f964bf64e` | +138 −3 | +138 −3 |
| [5026](https://github.com/Pumpkin-MC/Pumpkin/pull/5026) | feat(protocol): support dynamic synced registries and holder components | MidnightDoes | `ef4bb0ed7` | `3a715aa9b` | +1565 −555 | +620 −330 |
| [5030](https://github.com/Pumpkin-MC/Pumpkin/pull/5030) | perf(world): walk only POI sections when measuring village distance | mateusrovedaa | `673d6e200` | `9be22d1ab` | +67 −20 | +27 −49 |
| [5032](https://github.com/Pumpkin-MC/Pumpkin/pull/5032) | fix(world): persist the game time across restarts | mateusrovedaa | `6b97763fd` | `2878e4250` | +18 −3 | +18 −3 |
| [5035](https://github.com/Pumpkin-MC/Pumpkin/pull/5035) | fix(world): give each created world its own key | TheCalypso | `7852f573d` | `44a2110f3` | +595 −74 | +609 −87 |
| [5038](https://github.com/Pumpkin-MC/Pumpkin/pull/5038) | fix(world): prevent chunk status case mismatch from overwriting chunk | calicokatsu | `0bad3fb8e` | `b8fe9a5c4` | +181 −28 | +171 −28 |
| [5045](https://github.com/Pumpkin-MC/Pumpkin/pull/5045) | fix(item): align mace and critical hits with vanilla | Harkuu0 | `4e90842a6` | `6883aaa69` | +14 −4 | +13 −3 |
| [5046](https://github.com/Pumpkin-MC/Pumpkin/pull/5046) | fix(player): align movement sleep check with bed state | Lyzev | `929cbdbdb` | `13eb9aafe` | +1 −1 | +1 −1 |
| [5063](https://github.com/Pumpkin-MC/Pumpkin/pull/5063) | fix(util): match vanilla position seeds when the X product overflows | Rennex07 | `f6d09118b` | `b6376a7e2` | +8 −11 | +8 −11 |
| [5069](https://github.com/Pumpkin-MC/Pumpkin/pull/5069) | fix(entity): unify vehicle mounting and passenger lifecycle | Devidence7 | `1d42ad179` | `9edcfff9e` | +6285 −986 | +47 −28 |
| [5071](https://github.com/Pumpkin-MC/Pumpkin/pull/5071) | feat(plugin): add permission requirements to command nodes | Rennex07 | `4a07d7a72` | `454ffb554` | +23 −0 | +23 −0 |
| [5072](https://github.com/Pumpkin-MC/Pumpkin/pull/5072) | fix(net): clean up stalled Java joins | denys-shatin | `84e1e6571` | `bbf483d1b` | +555 −167 | +187 −90 |
| [5073](https://github.com/Pumpkin-MC/Pumpkin/pull/5073) | fix(player): update and broadcast tab-list ping latencies | royvortex | `9304486e5` | `57e792b98` | +333 −31 | +142 −24 |
| [5078](https://github.com/Pumpkin-MC/Pumpkin/pull/5078) | fix(entity): finalize portal zombified piglin spawns and equip weapon… | royvortex | `abc9d716c` | `c74968ec8` | +698 −158 | +145 −59 |
| [5081](https://github.com/Pumpkin-MC/Pumpkin/pull/5081) | fix(biomes): preserve biome label for each block in chunk loaded from vanilla world | calicokatsu | `a1b60799f` | `57d4f231e` | +1066 −63 | +1066 −63 |
| [5084](https://github.com/Pumpkin-MC/Pumpkin/pull/5084) | perf(entity): skip the vehicle lock for entities that aren't riding | zinedinp | `7189599a3` | `facf1d197` | +39 −44 | +39 −44 |
| [5096](https://github.com/Pumpkin-MC/Pumpkin/pull/5096) | fix(inventory): make Bedrock block pick respect max_slots | rkestt | `cd53b03f3` | `0bf55acd9` | +92 −36 | +97 −111 |
| [5098](https://github.com/Pumpkin-MC/Pumpkin/pull/5098) | fix(command): suggest command names for the first word | zinedinp | `6d125d557` | `0de729c0c` | +159 −54 | +159 −54 |
| [5102](https://github.com/Pumpkin-MC/Pumpkin/pull/5102) | fix(command): sync the clock when advance_time changes | rkestt | `9581f0dd6` | `4ed94a6ef` | +85 −0 | +97 −3 |
| [5120](https://github.com/Pumpkin-MC/Pumpkin/pull/5120) | fix(entity): play the cushion get-up sound when a passenger dismounts | soggytoast1 | `6e9dbaa60` | `9a6c664cb` | +68 −1 | +68 −1 |
| [5121](https://github.com/Pumpkin-MC/Pumpkin/pull/5121) | fix(entity): break paintings and item frames that lose their support | soggytoast1 | `7521075cb` | `7623f1029` | +292 −4 | +337 −43 |
| [5123](https://github.com/Pumpkin-MC/Pumpkin/pull/5123) | fix(crafting): keep full ItemStack data components for plugin recipes | navin1976 | `896896b6a` | `a53703554` | +29 −13 | +76 −17 |
| [5125](https://github.com/Pumpkin-MC/Pumpkin/pull/5125) | fix(bedrock): encode item components and potion aux values | navin1976 | `46aaff2b3` | `8bc60751a` | +526 −11 | +415 −46 |
| [5126](https://github.com/Pumpkin-MC/Pumpkin/pull/5126) | feat(bedrock): send PlayerEnchantOptions packet for enchanting tables | navin1976 | `9e4f75bfd` | `4526b5fef` | +762 −11 | +198 −12 |
| [5127](https://github.com/Pumpkin-MC/Pumpkin/pull/5127) | fix(item): improve crossbow to more vanilla | MidnightDoes | `b9465d601` | `750da1bcd` | +269 −200 | +182 −165 |
| [5133](https://github.com/Pumpkin-MC/Pumpkin/pull/5133) | fix(block): generate deferred barrel loot | Rennex07 | `f88c096f9` | `fca103ed6` | +229 −24 | +229 −24 |
| [5145](https://github.com/Pumpkin-MC/Pumpkin/pull/5145) | perf(entity): skip pairing locks when removing unseen viewers | nakoulaf4 | `b0208425c` | `2a6876256` | +14 −0 | +12 −0 |
| [5150](https://github.com/Pumpkin-MC/Pumpkin/pull/5150) | fix(block): correct smithing upgrades and armor trims | denys-shatin | `ce20ebd36` | `511f26ccc` | +2117 −391 | +1637 −350 |
| [5294](https://github.com/Pumpkin-MC/Pumpkin/pull/5294) | fix(plugins): Undo WIT breakage from Java 26.4.1 | QuantumSegfault | `8dea5a1dd` | `f1bdf33d2` | +4 −5 | +8 −6 |
| [5295](https://github.com/Pumpkin-MC/Pumpkin/pull/5295) | fix(block): apply cauldron levels set by event listeners | craftavianet | `0dd63d7a8` | `2bc127b2b` | +82 −59 | +91 −67 |
| [5297](https://github.com/Pumpkin-MC/Pumpkin/pull/5297) | fix(block): require both small dripleaf halves for bone meal | craftavianet | `1ae06743c` | `fa1950e4a` | +55 −46 | +55 −46 |
| [5298](https://github.com/Pumpkin-MC/Pumpkin/pull/5298) | fix(bedrock): include Bedrock players in the Java server list | craftavianet | `f98ce8448` | `33fb8a3a0` | +19 −13 | +42 −29 |
| [5299](https://github.com/Pumpkin-MC/Pumpkin/pull/5299) | fix(java): keep the light level when using Pick Block | craftavianet | `230f5cef2` | `d3a507cf7` | +8 −1 | +20 −2 |
| [5300](https://github.com/Pumpkin-MC/Pumpkin/pull/5300) | feat(block): grow huge Nether fungi with bone meal | craftavianet | `c7aab46dd` | `58c4090a0` | +68 −2 | +68 −2 |
| [5301](https://github.com/Pumpkin-MC/Pumpkin/pull/5301) | fix(block): bound sponge absorption by the water path | craftavianet | `eb12db6f0` | `9904d6e65` | +27 −37 | +28 −38 |
| [5302](https://github.com/Pumpkin-MC/Pumpkin/pull/5302) | fix(block): spread glow lichen to one valid face with bone meal | craftavianet | `6c5bf53c9` | `c2793264e` | +75 −22 | +75 −22 |
| [5303](https://github.com/Pumpkin-MC/Pumpkin/pull/5303) | fix(block): allow nylium to spread under clear glass | craftavianet | `7b67f51a9` | `91f9b9cff` | +1 −6 | +2 −6 |
| [5304](https://github.com/Pumpkin-MC/Pumpkin/pull/5304) | fix(block): check double plant halves in the direction of the update | craftavianet | `775ae78e7` | `79c37f942` | +31 −19 | +31 −19 |
| [5305](https://github.com/Pumpkin-MC/Pumpkin/pull/5305) | fix(block): recheck leaf litter support on side updates | craftavianet | `d3300cc75` | `655e8d958` | +19 −12 | +19 −12 |
| [5306](https://github.com/Pumpkin-MC/Pumpkin/pull/5306) | fix(block): let pale hanging moss attach to leaves | craftavianet | `1b844f17f` | `c552ed3cd` | +3 −1 | +3 −1 |
| [5307](https://github.com/Pumpkin-MC/Pumpkin/pull/5307) | fix(block): allow sea pickles on partial top faces | craftavianet | `94080b96c` | `680fbdbdf` | +5 −3 | +5 −3 |
| [5308](https://github.com/Pumpkin-MC/Pumpkin/pull/5308) | fix(jukebox): stop sending block entity NBT to client and fix spawn offsets | vitiacat | `180893130` | `9ab6360b9` | +5 −16 | +4 −19 |
| [5309](https://github.com/Pumpkin-MC/Pumpkin/pull/5309) | fix(entity): finish item use only in the hand that used it | NielsMooren | `b5e1061f2` | `7fb1887fd` | +256 −62 | +259 −66 |
| [5313](https://github.com/Pumpkin-MC/Pumpkin/pull/5313) | fix(block): pick block and shears on nether vines | tigertvgamingv2-design | `08abe4986` | `5e769f31b` | +126 −24 | +128 −27 |
| [5315](https://github.com/Pumpkin-MC/Pumpkin/pull/5315) | fix(nbt): allow larger arrays for on-disk structure templates | rkestt | `794197ac8` | `f832350bf` | +110 −31 | +116 −35 |
| [5316](https://github.com/Pumpkin-MC/Pumpkin/pull/5316) | fix(command): keep the namespace in template names for /place template | rkestt | `110884349` | `1bb71daca` | +1 −1 | +2 −6 |
| [5324](https://github.com/Pumpkin-MC/Pumpkin/pull/5324) | fix(plugin): report the entity type name in EntitySpawnEvent | Rennex07 | `8ba5f5395` | `8104d9427` | +70 −4 | +70 −4 |
| [5334](https://github.com/Pumpkin-MC/Pumpkin/pull/5334) | fix(plugin): load signing key for plugins from JSON response body | FlorianLang06 | `99830c10d` | `0568110ba` | +73 −6 | +45 −7 |
| [5339](https://github.com/Pumpkin-MC/Pumpkin/pull/5339) | fix(world): send block events to players within 64 blocks | zinedinp | `c87a9c616` | `ecaf0da54` | +61 −2 | +61 −2 |
| [5348](https://github.com/Pumpkin-MC/Pumpkin/pull/5348) | perf(world): flush only changed block entities and look up scheduled-tick chunks once per tick | zinedinp | `0c55dd08c` | `eae722130` | +956 −580 | +545 −543 |
| [5353](https://github.com/Pumpkin-MC/Pumpkin/pull/5353) | Fix/tracker dec23 | craftavianet | `66b2b8138` | `81b86a995` | +1860 −192 | +46 −14 |
| [5356](https://github.com/Pumpkin-MC/Pumpkin/pull/5356) | fix(block): match vanilla shelf interactions and powered connections | MegalithOfficial | `636cf7f80` | `fc70d9db9` | +394 −198 | +406 −190 |
| [5357](https://github.com/Pumpkin-MC/Pumpkin/pull/5357) | fix(block): apply the cooking fuel's speed multiplier in furnaces | TheDyXer | `bb0360852` | `8d154f198` | +103 −7 | +105 −7 |
| [5358](https://github.com/Pumpkin-MC/Pumpkin/pull/5358) | perf(advancement): index inventory_changed and recipe_unlocked listeners | sting-raider | `e0a459969` | `114345e00` | +889 −124 | +65 −6 |

### Ports that differ in scope

These ports took only part of the pull request or solve it in another way. The list covers known differences; compare the line counts above for the others.

| Pull request | What is different here |
| --: | :-- |
| [3744](https://github.com/Pumpkin-MC/Pumpkin/pull/3744) | Spectator camera checks only. The `can_hit` changes on single entity types were not ported. |
| [3925](https://github.com/Pumpkin-MC/Pumpkin/pull/3925) | `BlockFromToEvent` reports the right source. The new WIT field was left out because WIT 0.2.1 is frozen. |
| [4010](https://github.com/Pumpkin-MC/Pumpkin/pull/4010) | The scheduler already stored long delays, so only the API and the callers that cut delays off changed. |
| [4068](https://github.com/Pumpkin-MC/Pumpkin/pull/4068) | Left out: closing the menu on a click, which vanilla does not do. |
| [4114](https://github.com/Pumpkin-MC/Pumpkin/pull/4114) | Only the structure void GameTest. The tag logic was already here. |
| [4152](https://github.com/Pumpkin-MC/Pumpkin/pull/4152) | Only the reported block and the hand resync on cancel. |
| [4333](https://github.com/Pumpkin-MC/Pumpkin/pull/4333) | Only `/data get entity`. Selectors already had `SelectedItem`. |
| [4375](https://github.com/Pumpkin-MC/Pumpkin/pull/4375) | Uses our loot predicates instead of the separate predicate code of the pull request. |
| [4501](https://github.com/Pumpkin-MC/Pumpkin/pull/4501) | Only the game rules sent to the client and the guard against two respawns at once. |
| [4525](https://github.com/Pumpkin-MC/Pumpkin/pull/4525) | Left out: displays for old clients and the resend loop. |
| [4671](https://github.com/Pumpkin-MC/Pumpkin/pull/4671) | The extracted data came from 26.3 and was adjusted to 26.4. |
| [4728](https://github.com/Pumpkin-MC/Pumpkin/pull/4728) | Only the missing part: moving blocks count as taken space. |
| [5026](https://github.com/Pumpkin-MC/Pumpkin/pull/5026) | Items are decoded with one server-wide registry snapshot, not with the registries each client got at login. |
| [5069](https://github.com/Pumpkin-MC/Pumpkin/pull/5069) | Only the fixes for rider falls, paddling, switching vehicles, the boat drop position and the `/ride mount` message. The rewrite and its 3 second remount cooldown were left out; the cooldown contradicts vanilla. |
| [5072](https://github.com/Pumpkin-MC/Pumpkin/pull/5072) | A stalled join ends by closing the connection. The separate save guard and the bot test were not ported. |
| [5078](https://github.com/Pumpkin-MC/Pumpkin/pull/5078) | The changes to `living.rs`, `spawn.rs` and `zombified_piglin.rs` were not ported. |
| [5126](https://github.com/Pumpkin-MC/Pumpkin/pull/5126) | The pull request also contained 5125, which has its own commit here. |
| [5150](https://github.com/Pumpkin-MC/Pumpkin/pull/5150) | Left out: its click handling, the access check and about 320 lines for Bedrock. |
| [5334](https://github.com/Pumpkin-MC/Pumpkin/pull/5334) | Only the parsing fix for the signing key. |
| [5348](https://github.com/Pumpkin-MC/Pumpkin/pull/5348) | Only the queue of changed block entities. The scheduled tick snapshot was left out because it showed no measurable gain. |
| [5353](https://github.com/Pumpkin-MC/Pumpkin/pull/5353) | Only four parts of a large draft: fractional furnace experience, chest pairing by the sneak key, spectators not pushed up, and two GameTests. |
| [5358](https://github.com/Pumpkin-MC/Pumpkin/pull/5358) | A cached check by item id instead of an index for each player. Not benchmarked. |

## Reviewed and not ported

| Pull request | Title | Reason |
| --: | :-- | :-- |
| [3243](https://github.com/Pumpkin-MC/Pumpkin/pull/3243) | fix: release disconnected player ownership cycles | No reference cycle keeps players alive here: the sync handler is weak, and players and tracker viewers are dropped when they leave. |
| [3658](https://github.com/Pumpkin-MC/Pumpkin/pull/3658) | fix(block): emit block_change game event on chiseled bookshelf book changes | Already here: the chiseled bookshelf emits `block_change`. |
| [3863](https://github.com/Pumpkin-MC/Pumpkin/pull/3863) | fix(redstone): observers actually match vanilla now | Already covered by the scheduled tick rework in `c0763a5a3`. |
| [3896](https://github.com/Pumpkin-MC/Pumpkin/pull/3896) | fix(item): give bundles vanilla's click, use and sync behaviour | Our own bundle port `4c8c7f3fc` covers it. |
| [3996](https://github.com/Pumpkin-MC/Pumpkin/pull/3996) | fix(net): validate client supplied positions in move vehicle and bedrock input | Positions are already validated. Small gap left: vehicle moves do not check `has_client_loaded()`. |
| [3999](https://github.com/Pumpkin-MC/Pumpkin/pull/3999) | fix(protocol): bound how deeply item stack templates may nest | `ComponentDepthGuard` already limits nested item templates. |
| [4055](https://github.com/Pumpkin-MC/Pumpkin/pull/4055) | fix(protocol): bound how deeply block predicates may nest | The same guard and a count limit already cover block predicates. |
| [4069](https://github.com/Pumpkin-MC/Pumpkin/pull/4069) | fix(command): require permission level 2 for entity selectors | Selectors already need permission level 2. |
| [4323](https://github.com/Pumpkin-MC/Pumpkin/pull/4323) | fix(text): accept legacy clickEvent and hoverEvent from pre-1.21.5 datapacks | Contradicts vanilla, which reads only `click_event` and `hover_event`. |
| [4334](https://github.com/Pumpkin-MC/Pumpkin/pull/4334) | fix(item): read styled lore and item names given as SNBT in item arguments | Styled lore and names in item arguments already work here. |
| [4476](https://github.com/Pumpkin-MC/Pumpkin/pull/4476) | fix(plugin): run wasm scheduled tasks inside the server tick | The tick would wait without limit for every scheduled guest task, so one slow plugin could freeze the server. |
| [4732](https://github.com/Pumpkin-MC/Pumpkin/pull/4732) | fix(wasm): refresh open plugin GUI windows right after gui.set-item/clear-items | Changes only the v0.1 plugin host, which Puffkin removed. |
| [4738](https://github.com/Pumpkin-MC/Pumpkin/pull/4738) | fix(block): send eyeblossom transform particle with trail options | Already in Pumpkin's `master` through `c4db2ca1f`. |
| [4739](https://github.com/Pumpkin-MC/Pumpkin/pull/4739) | fix(world): send explosion knockback to players | Built on the 26.3 packet layout. `1d7c099a9` fixes the remaining explosion knockback bug in our own way. |
| [5047](https://github.com/Pumpkin-MC/Pumpkin/pull/5047) | fix(plugin): avoid blocking runtime workers during event dispatch | The claimed problem does not exist, and the change could deadlock nested plugin calls. |
| [5048](https://github.com/Pumpkin-MC/Pumpkin/pull/5048) | fix(plugin): avoid firing permission events from host checks | Permission checks from plugins would no longer fire `PlayerPermissionCheckEvent`. |
| [5050](https://github.com/Pumpkin-MC/Pumpkin/pull/5050) | fix(player): send CPlayerRotation for rotation-only teleports | Vanilla sends the rotation packet only for `/rotate`, which `5d40fd814` covers. |
| [5130](https://github.com/Pumpkin-MC/Pumpkin/pull/5130) | feat(block): implement beacon block entity lifecycle and beam | Pumpkin's `master` already has a fuller beacon rewrite, `64853977a`. |
| [5131](https://github.com/Pumpkin-MC/Pumpkin/pull/5131) | fix(block): push entities up when dirt path turns to dirt | Replaced by 4920. |
| [5132](https://github.com/Pumpkin-MC/Pumpkin/pull/5132) | fix(block): push entities up when farmland turns to dirt | Replaced by 4920. |

## Not reviewed in detail

Nobody checked the code of these pull requests against Puffkin or vanilla, so being listed here does not mean that they are wrong.

### Region scheduler

Left out on purpose. It is a large stack of connected pull requests that changes how worlds tick.

| Pull request | Title |
| --: | :-- |
| [5007](https://github.com/Pumpkin-MC/Pumpkin/pull/5007) | feat: add region-aware scheduling |
| [5105](https://github.com/Pumpkin-MC/Pumpkin/pull/5105) | feat(scheduler): separate simulation and background work |
| [5106](https://github.com/Pumpkin-MC/Pumpkin/pull/5106) | feat(scheduler): add region scheduling and ownership |
| [5108](https://github.com/Pumpkin-MC/Pumpkin/pull/5108) | feat(scheduler): coordinate operations across multiple regions |
| [5109](https://github.com/Pumpkin-MC/Pumpkin/pull/5109) | feat(world): group loaded chunks and entities into regions |
| [5110](https://github.com/Pumpkin-MC/Pumpkin/pull/5110) | feat(world): coordinate generator changes during chunk generation |
| [5112](https://github.com/Pumpkin-MC/Pumpkin/pull/5112) | feat(world): route world operations through their owning regions |
| [5114](https://github.com/Pumpkin-MC/Pumpkin/pull/5114) | fix(world): preserve entity data across chunk saves and unloads |
| [5117](https://github.com/Pumpkin-MC/Pumpkin/pull/5117) | feat(world): collect and process chunk ticks by region |
| [5137](https://github.com/Pumpkin-MC/Pumpkin/pull/5137) | feat(world): distribute weather and spawning across regions |
| [5139](https://github.com/Pumpkin-MC/Pumpkin/pull/5139) | perf(entity): reduce repeated work in mob goals and damage checks |
| [5140](https://github.com/Pumpkin-MC/Pumpkin/pull/5140) | feat(player): process player input and ticks within regions |
| [5141](https://github.com/Pumpkin-MC/Pumpkin/pull/5141) | feat(entity): schedule entity ticks and tracking by region |
| [5142](https://github.com/Pumpkin-MC/Pumpkin/pull/5142) | feat(plugin-runtime): preserve region access across plugin callbacks |
| [5143](https://github.com/Pumpkin-MC/Pumpkin/pull/5143) | feat(plugin-api): expose region and entity scheduling to plugins |
| [5144](https://github.com/Pumpkin-MC/Pumpkin/pull/5144) | feat(server): allow regions to tick independently |

### Monitoring

Left out on purpose. Puffkin has its own profiler, see [PROFILING.md](PROFILING.md).

| Pull request | Title |
| --: | :-- |
| [4776](https://github.com/Pumpkin-MC/Pumpkin/pull/4776) | monitoring/01 overview tick |
| [4777](https://github.com/Pumpkin-MC/Pumpkin/pull/4777) | monitoring/02 networking |
| [4778](https://github.com/Pumpkin-MC/Pumpkin/pull/4778) | monitoring/03 chunks |
| [4779](https://github.com/Pumpkin-MC/Pumpkin/pull/4779) | monitoring/04 world simulation |
| [4780](https://github.com/Pumpkin-MC/Pumpkin/pull/4780) | monitoring/05 entity simulation |
| [4781](https://github.com/Pumpkin-MC/Pumpkin/pull/4781) | monitoring/06 player experience |
| [4782](https://github.com/Pumpkin-MC/Pumpkin/pull/4782) | monitoring/07 cpu threading |
| [4783](https://github.com/Pumpkin-MC/Pumpkin/pull/4783) | monitoring/08 memory allocations |
| [4784](https://github.com/Pumpkin-MC/Pumpkin/pull/4784) | monitoring/09 resources reliability |
| [4785](https://github.com/Pumpkin-MC/Pumpkin/pull/4785) | monitoring/10 plugins commands |

### Plugin API rewrites and drafts

Left out on purpose. They are drafts, belong to a v0.3 API or generate the whole API anew.

| Pull request | Title |
| --: | :-- |
| [4894](https://github.com/Pumpkin-MC/Pumpkin/pull/4894) | feat(plugin): add v0.2 batch block, display, chunk ticket, visibility and input APIs |
| [4895](https://github.com/Pumpkin-MC/Pumpkin/pull/4895) | feat(plugin): add v0.2 item bytes, double chest, loot, GUI ID and offline player APIs |
| [5004](https://github.com/Pumpkin-MC/Pumpkin/pull/5004) | refactor(plugin)!: remove the legacy chunk generator API |
| [5008](https://github.com/Pumpkin-MC/Pumpkin/pull/5008) | Feat/plugin api only |
| [5138](https://github.com/Pumpkin-MC/Pumpkin/pull/5138) | feat(plugin): generate the v0.2 plugin API with the API compiler |

### Overlap with our own work

Puffkin has its own changes in the same area. Compare before taking anything.

| Pull request | Title | Ours |
| --: | :-- | :-- |
| [3987](https://github.com/Pumpkin-MC/Pumpkin/pull/3987) | fix(command): support execute store score | `68cd75f00` (4371) adds `execute store` |
| [4347](https://github.com/Pumpkin-MC/Pumpkin/pull/4347) | fix(command): support datapack block tags in execute if/unless block | `666ef8fe5` (5005) covers the data pack tags |
| [4349](https://github.com/Pumpkin-MC/Pumpkin/pull/4349) | feat(weather): vanilla-parity weather, per-world cycles, data-driven phases | `4233423b0` keeps weather across restarts |
| [4514](https://github.com/Pumpkin-MC/Pumpkin/pull/4514) | fix(entity): send attributes when a player starts tracking a living entity | `1fb93cbd4` sends attributes on join and respawn |
| [4709](https://github.com/Pumpkin-MC/Pumpkin/pull/4709) | fix(command): clamp negative /xp add levels and keep the message sign | `7e4b79dc1` (4833) changes the same `/xp add` messages |
| [4787](https://github.com/Pumpkin-MC/Pumpkin/pull/4787) | perf(chunk): generate on every core at idle priority on Linux | `5046a9878` limits the generation workers |
| [4788](https://github.com/Pumpkin-MC/Pumpkin/pull/4788) | perf(server): give freed heap memory back to the system on glibc | `fe8ed0935` returns free heap pages |
| [4962](https://github.com/Pumpkin-MC/Pumpkin/pull/4962) | feat(scoreboard): Java scoreboard parity | `4233423b0` and `33fec0c1d` save scoreboards and add commands |

### Everything else

These are the first place to look for more fixes and features.

| Pull request | Title | Author |
| --: | :-- | :-- |
| [2506](https://github.com/Pumpkin-MC/Pumpkin/pull/2506) | perf(world): optimize chunk-local block writes during noise generation | JamieLittle16 |
| [2858](https://github.com/Pumpkin-MC/Pumpkin/pull/2858) | feat(build): decrease incremental build times by ~1.5x | BjornTheProgrammer |
| [3149](https://github.com/Pumpkin-MC/Pumpkin/pull/3149) | fix(plugin): fire VehicleMoveEvent and honor cancellation | Neol3108 |
| [3320](https://github.com/Pumpkin-MC/Pumpkin/pull/3320) | perf(world): avoid repeated scans when packing dense palettes | JulesB40 |
| [3427](https://github.com/Pumpkin-MC/Pumpkin/pull/3427) | perf(bedrock): Reuse indexed palettes for Bedrock chunk packets | nobuildersnotools |
| [3493](https://github.com/Pumpkin-MC/Pumpkin/pull/3493) | feat(scheduler): add cancellation and completion tracking to scheduler | Phoenixxo |
| [3497](https://github.com/Pumpkin-MC/Pumpkin/pull/3497) | feat(plugin): add spawn_falling_block API | Neol3108 |
| [3507](https://github.com/Pumpkin-MC/Pumpkin/pull/3507) | fix(loot): preserve block entity components in drops | younghyun1 |
| [3755](https://github.com/Pumpkin-MC/Pumpkin/pull/3755) | feat(plugin): add event registration w/ handler and unregistration | Phoenixxo |
| [3778](https://github.com/Pumpkin-MC/Pumpkin/pull/3778) | feat: vanilla world types for new worlds, and decorated flat worlds | GFoniX |
| [3846](https://github.com/Pumpkin-MC/Pumpkin/pull/3846) | Slovenian translation | Mihec708 |
| [3848](https://github.com/Pumpkin-MC/Pumpkin/pull/3848) | perf(world): chunk memory optimisation(s) and benchmarks | xnacly |
| [3887](https://github.com/Pumpkin-MC/Pumpkin/pull/3887) | feat: support dynamically adding registries | EricApostal |
| [4067](https://github.com/Pumpkin-MC/Pumpkin/pull/4067) | fix(bedrock): spawn a player only on its first completed pack response | WhiteProject1 |
| [4096](https://github.com/Pumpkin-MC/Pumpkin/pull/4096) | feat(plugin): add comprehensive wasm plugin errors | Phoenixxo |
| [4110](https://github.com/Pumpkin-MC/Pumpkin/pull/4110) | fix(map): point the player map icon the way the player faces | ida64 |
| [4337](https://github.com/Pumpkin-MC/Pumpkin/pull/4337) | fix(entity): load and save block display block_state | wsuites |
| [4374](https://github.com/Pumpkin-MC/Pumpkin/pull/4374) | fix(world): persist datapack state and riding trees across restarts | wsuites |
| [4378](https://github.com/Pumpkin-MC/Pumpkin/pull/4378) | fix(entity): position riders, read display transformations and fix execute gaps | wsuites |
| [4595](https://github.com/Pumpkin-MC/Pumpkin/pull/4595) | feat(plugin): add plugin commands for unloading, loading and reloading on specific plugins | zinedinp |
| [4611](https://github.com/Pumpkin-MC/Pumpkin/pull/4611) | feat(entity): vanilla parity for boats and minecarts | Devidence7 |
| [4634](https://github.com/Pumpkin-MC/Pumpkin/pull/4634) | feat(plugin): support deferred login admission | Neol3108 |
| [4638](https://github.com/Pumpkin-MC/Pumpkin/pull/4638) | perf(world): batch packets per tick and send movement from the entity tracker | qhashofficial |
| [4642](https://github.com/Pumpkin-MC/Pumpkin/pull/4642) | feat(plugin): expose transport latency through the v0.2 API | Neol3108 |
| [4667](https://github.com/Pumpkin-MC/Pumpkin/pull/4667) | 1.8.9 Combat mode | eveeifyeve |
| [4691](https://github.com/Pumpkin-MC/Pumpkin/pull/4691) | fix(plugin): fire chunk lifecycle notifications | Neol3108 |
| [4694](https://github.com/Pumpkin-MC/Pumpkin/pull/4694) | perf(startup): parallelize server initialization and datapack loading | AdmerPRO |
| [4743](https://github.com/Pumpkin-MC/Pumpkin/pull/4743) | fix: prepare pumpkin for Rust 1.101 | Phoenixxo |
| [4772](https://github.com/Pumpkin-MC/Pumpkin/pull/4772) | feat(config): add a player collisions switch under [collisions] | qhashofficial |
| [4773](https://github.com/Pumpkin-MC/Pumpkin/pull/4773) | feat(entity): scale tracking ranges by the entity broadcast range | qhashofficial |
| [4774](https://github.com/Pumpkin-MC/Pumpkin/pull/4774) | perf(world): look up who the players push in parallel | qhashofficial |
| [4815](https://github.com/Pumpkin-MC/Pumpkin/pull/4815) | fix(world): widen chunk and dimension height limits from i8 to i32 | ThePhoenix49 |
| [4865](https://github.com/Pumpkin-MC/Pumpkin/pull/4865) | feat(dialog): registry dialog ids and datapack tag support | xpokrzywa |
| [4891](https://github.com/Pumpkin-MC/Pumpkin/pull/4891) | test(plugin): add v0.2 component fixtures and coverage | Phoenixxo |
| [4896](https://github.com/Pumpkin-MC/Pumpkin/pull/4896) | fix(fishing): dispatch PlayerFishEvent for casting, bite, catch, and reel-in actions | MMRyanSheep |
| [4927](https://github.com/Pumpkin-MC/Pumpkin/pull/4927) | feat(plugin): expose living entity jumping and death ticks | WinTone01 |
| [4930](https://github.com/Pumpkin-MC/Pumpkin/pull/4930) | feat(plugin): let plugins fix the size of an entity | WinTone01 |
| [4931](https://github.com/Pumpkin-MC/Pumpkin/pull/4931) | feat(plugin): let plugins stop two entities pushing each other | WinTone01 |
| [4932](https://github.com/Pumpkin-MC/Pumpkin/pull/4932) | feat(plugin): let plugins steer a mob like a rider | WinTone01 |
| [4958](https://github.com/Pumpkin-MC/Pumpkin/pull/4958) | feat(entity)!: rework attributes and status effects for vanilla parity | zinedinp |
| [5000](https://github.com/Pumpkin-MC/Pumpkin/pull/5000) | fix(bedrock): Reorganize Bedrock Protocol & Fix for v2259 | QuantumSegfault |
| [5031](https://github.com/Pumpkin-MC/Pumpkin/pull/5031) | fix(entity): save and load the sleeping position of villagers | mateusrovedaa |
| [5034](https://github.com/Pumpkin-MC/Pumpkin/pull/5034) | feat(entity): attribute rework with a change event | zinedinp |
| [5049](https://github.com/Pumpkin-MC/Pumpkin/pull/5049) | fix(player): defer mining efficiency attribute update | Lyzev |
| [5087](https://github.com/Pumpkin-MC/Pumpkin/pull/5087) | perf: reduce chunk, entity, and mob tick overhead | Harkuu0 |
| [5099](https://github.com/Pumpkin-MC/Pumpkin/pull/5099) | feat(plugin): let plugins add packets after a received one | zinedinp |
| [5101](https://github.com/Pumpkin-MC/Pumpkin/pull/5101) | feat: vanilla parity for advancements system | AdmerPRO |
| [5312](https://github.com/Pumpkin-MC/Pumpkin/pull/5312) | feat(world): implement Paper-style Anti-Xray with three obfuscation modes | Q2297045667 |
| [5329](https://github.com/Pumpkin-MC/Pumpkin/pull/5329) | perf(noise): add AVX2 Perlin noise and volume sampling fast paths | sting-raider |
| [5330](https://github.com/Pumpkin-MC/Pumpkin/pull/5330) | perf(biome): pre-flatten biome R-tree to 32-byte i16 nodes with AVX2 lookup | sting-raider |
| [5332](https://github.com/Pumpkin-MC/Pumpkin/pull/5332) | fix(plugin): remove registered commands on plugin unload | noctiro |
| [5342](https://github.com/Pumpkin-MC/Pumpkin/pull/5342) | refactor(world): move cold World methods out of mod.rs (move-only, part 2) | zinedinp |
| [5346](https://github.com/Pumpkin-MC/Pumpkin/pull/5346) | fix(tests): prevent worker leaks and improve test performance | Devidence7 |
| [5351](https://github.com/Pumpkin-MC/Pumpkin/pull/5351) | feat(plugin-api): add cancellable world save checkpoint | Sunakier |

## Pumpkin commits after the last merge

Pumpkin's `master` had 12 more commits when this file was written, up to `2abfd3266a6f3f47ec55e1a51ec09024f5e3c10a`. None of them are merged. Puffkin has eight of the changes through its own ports.

| Pull request | Title | Pumpkin commit | In Puffkin |
| --: | :-- | :-- | :-- |
| [5359](https://github.com/Pumpkin-MC/Pumpkin/pull/5359) | fix(nbt): propagate serialization errors to prevent truncated saves | `e3d25c537` | `b7f8ccc62`, with a difference |
| [5360](https://github.com/Pumpkin-MC/Pumpkin/pull/5360) | fix(world): retry failed region flushes when chunk hashes match | `219fb1a1c` | `4ef0cc7c8` |
| [5356](https://github.com/Pumpkin-MC/Pumpkin/pull/5356) | fix(block): match vanilla shelf interactions and powered connections | `00a490d21` | `fc70d9db9`, from an earlier version of the pull request |
| [5084](https://github.com/Pumpkin-MC/Pumpkin/pull/5084) | perf(entity): skip the vehicle lock for entities that aren't riding | `949954bda` | `facf1d197` |
| [5339](https://github.com/Pumpkin-MC/Pumpkin/pull/5339) | fix(world): send block events to players within 64 blocks | `698f845fc` | `ecaf0da54` |
| [5342](https://github.com/Pumpkin-MC/Pumpkin/pull/5342) | refactor(world): move cold World methods out of mod.rs (move-only, part 2) | `df87ae55a` | No |
| [5363](https://github.com/Pumpkin-MC/Pumpkin/pull/5363) | fix(block): match vanilla chiseled bookshelf interactions and storage | `a8c53eb2b` | No |
| [5316](https://github.com/Pumpkin-MC/Pumpkin/pull/5316) | fix(command): keep the namespace in template names for /place template | `32965c5c3` | `1bb71daca` |
| [4826](https://github.com/Pumpkin-MC/Pumpkin/pull/4826) | fix(entity): a passenger's chunk view follows its vehicle | `418af1001` | `35ffea127` |
| [4952](https://github.com/Pumpkin-MC/Pumpkin/pull/4952) | fix(world): send the new world's clock when a player changes world | `0d3e25ce7` | `80f40a666` |
| [5367](https://github.com/Pumpkin-MC/Pumpkin/pull/5367) | fix(ai): treat open doors as open when pathfinding | `d75f02e07` | No |
| [5346](https://github.com/Pumpkin-MC/Pumpkin/pull/5346) | fix(tests): prevent worker leaks and improve test performance | `2abfd3266` | No |

5359 refuses to save a chunk, player or world file that contains a string over 65,535 bytes. Our port saves an empty string in its place and keeps everything else, like vanilla `NbtIo.write`. Otherwise one such string would stop the file from ever being saved again.
