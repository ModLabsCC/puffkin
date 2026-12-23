# Fabric mod support in Rust

Status: parked on 2026-12-23. Nothing is built. The direction below is a proposal and has not been approved as a design. Figures are from that day.

## Intent

Players drop a supported Fabric mod into `mods/` and it works on Blazekin. The server stays pure Rust and keeps its low memory use.

## Goals

- Popular client-side modpacks can join and play without setup.
- Selected mods work with the original, unmodified Fabric mod on the client.
- Dropping in the original jar is all a player has to do. Unsupported jars get a clear message.
- A server without mods pays nothing for this.

## Non-goals

- Running arbitrary mod jars. See [Why jars cannot run directly](#why-jars-cannot-run-directly).
- A Java runtime in the server.
- NeoForge. Its 26.4.1 builds were still beta and it has not been investigated further.
- Modpacks for other Minecraft versions. Blazekin accepts 26.4.1 clients only.

## Approach

Port the server half of chosen mods to Rust and build it into Blazekin. Voice chat already works this way: the client keeps the original mod and Blazekin implements its protocol in about 1,800 lines.

When a jar is dropped in:

1. Read the mod ID and version from `fabric.mod.json`.
2. Sort it into one of three groups and log the result:
   - **Supported:** switch on the built-in port.
   - **Not needed:** performance mods such as Lithium, and libraries such as Cloth Config.
   - **Not supported:** say so by name.
3. Load recipes, loot tables and tags from the jar's `data/` folder through the existing datapack loaders.
4. Take block, item and entity properties from data extracted during development. The [Extractor](https://github.com/Pumpkin-MC/Extractor) is a Fabric mod, so running it with the target mod installed should include the modded entries. This is untested.
5. Run behaviour from the Rust port.

Reading data from the player's own jar also avoids shipping the mod's files.

## Steps

| Step | Result | Size |
| --- | --- | --- |
| 1. Test popular client packs with a real client | A list of packs known to work | Small |
| 2. Fabric handshake, recipe sync and helper mods | Server features for Jade, AppleSkin, JEI and Xaero's maps | Medium |
| 3. Modded blocks, items, block entities and menus | The base for content mods | Large |
| 4. Farmer's Delight Refabricated | Proves the approach end to end | Large |

Steps 1 and 2 help the most players and do not touch the block system. Each step needs its own design before work starts.

Farmer's Delight Refabricated was chosen because it is on 26.4.1, is MIT licensed, has about 300 source files and is in 7 of the 32 packs that involve a server.

## What Blazekin is missing

- **Messages during login.** `handle_plugin_message` in [pending.rs](../../../crates/pumpkin-core/src/net/java/pending.rs) ignores every configuration-phase channel except the client brand. Fabric uses this phase to negotiate channels and to match registry IDs through `fabric:registry/sync`.
- **Recipe sync.** Fabric API has its own recipe sync payload in `fabric-recipe-api`. Whether JEI on 26.4.1 uses it still has to be confirmed.
- **Runtime blocks and items.** Blazekin has 1,311 blocks and 37,840 block states in static tables generated at compile time. Upstream has an open pull request, [Pumpkin-MC/Pumpkin#3887](https://github.com/Pumpkin-MC/Pumpkin/pull/3887), with 35 files and about 7,300 added lines. It had merge conflicts and covers blocks and items only.
- **Hooks for ports.** Custom block entities, menus and entities have no equivalent yet.

## Memory

- A `BlockState` is 40 bytes, so 5,000 modded states are about 200 KB.
- `BlockStateId` is a `u16`. Vanilla uses 37,840 of 65,536 values, which leaves about 27,700 for mods.
- Static tables for ports avoid heap use. Measure the resident memory of each port with its jar present and absent.

## Evidence

### Modpacks

The 60 most-downloaded Fabric modpacks on Modrinth, using the sides their authors declared:

- 28 are marked as not supporting a server, 25 require one and 7 are optional.
- 8 of those with a published mod list are on 26.4.1. None of the 8 requires a server.
- The large content packs are on 1.20.1 or 1.21.1, including the Cobblemon, Better MC and Prominence packs. Five of them contain more than 100 mods that both sides need.

CurseForge was not checked.

Mods available for 26.4.1 that have a server half, by how many of the 32 server-related packs contain them:

| Mod | Packs | Licence |
| --- | ---: | --- |
| Xaero's Minimap and World Map | 16 | All rights reserved |
| AppleSkin | 14 | Unlicense |
| Jade | 14 | CC BY-NC-SA 4.0 |
| No Chat Reports | 14 | WTFPL |
| Clumps | 12 | MIT |
| JEI | 9 | MIT |
| Simple Voice Chat (already supported) | 9 | All rights reserved |
| Farmer's Delight Refabricated | 7 | MIT |
| NetherPortalFix | 6 | All rights reserved |

Mods with restrictive licences need an independent implementation, as was done for [voice chat](../../../crates/pumpkin-core/src/net/voice_chat). Check the licence again before each port.

### Why jars cannot run directly

- Mods are Java bytecode that calls Minecraft's classes directly. In the NeoForge 1.21.1 builds of Create, Create Connected and Jade, 93 to 95% of references to the game went to Minecraft and the rest to the loader API. No Fabric content mod was measured.
- Create alone uses 4,338 Minecraft methods and fields, and 198 of its classes extend Minecraft classes.
- Mixins insert code into Minecraft's methods. Those methods do not exist in Blazekin. By file layout, 20 of 23 surveyed mods had mixins outside client code.
- Fabric API 26.4.1 lists 321 shared or server mixins. It also calls Minecraft in 352 of its 972 ordinary non-client classes, so reimplementing it does not remove the dependency on Minecraft's classes.

## Rejected for this goal

- **Reimplement Fabric API in Rust and run the jars.** The events are the small part. The Minecraft objects passed to them are the large part.
- **Transpile jars to Rust or WebAssembly.** The conversion is possible, but every call into live game state still needs a hand-written mapping. That was about 1,500 methods and fields for the three mods above. Mixins into classes Blazekin runs itself, such as `Entity`, `LivingEntity` and `Level`, would still fail.
- **Embed a Java runtime.** It needs the same mapping. A JVM holding only the vanilla registries used at least 250 MiB on Windows with a small heap. A fresh Blazekin used about 80 MiB on Linux.

## Paper and Spigot plugins

These are a separate topic and not part of this plan. They are easier to map than mods because the API is fixed: 5,549 abstract methods and 469 event classes in Paper 26.3. [PatchBukkit](https://github.com/Pumpkin-MC/PatchBukkit) runs them inside Pumpkin, but it needs Java and has not been tried with Blazekin.

## Open questions

- Do client packs such as Fabulously Optimized join and play without problems today?
- Which version ranges of a mod does one port accept, and what happens after a mod update changes its protocol or data?
- Should a server start when `mods/` contains an unsupported content mod?
- What happens to modded blocks and items in a world when the jar is removed?
- Are ports built into the server, as proposed, or shipped separately?

## Not tested

No Fabric client, mod or modpack was run against Blazekin for this document. The handshake and the Extractor idea come from reading code and need a real-client check first.
