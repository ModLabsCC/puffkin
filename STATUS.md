# Status for the website

[puffcube.net/puffkin](https://puffcube.net/puffkin) shows these tables and the numbers from [PARITY.md](PARITY.md). [ci/status.py](ci/status.py) reads both in every build, and the build fails if it doesn't understand them. **Everybody can read what is in here,** so write for people who run a server. Keep the details short, and leave out what the name or the state already says.

## Compatibility

"Works" needs a real client or program that tried it. "Partly" means that Puffkin lacks known things. What an older game cannot show does not count: the server still has it. "Untested" means that it is built, but only our own tests or bots have tried it.

| Group | What | State | Details |
| :-- | :-- | :-- | :-- |
| Games | Minecraft Java 26.4.1 | Works | The version Puffkin runs. |
| Games | Minecraft Java 1.7.2 to 26.3 | Works | Built in. Newer blocks, items and mobs show up as similar ones, or not at all. |
| Games | Minecraft Bedrock | Works | Built in. |
| Mods | [Axiom](https://axiom.moulberry.com) | Works | Built in. |
| Mods | [Simple Voice Chat 2.6](https://modrinth.com/plugin/simple-voice-chat) | Works | Built in. |
| Mods | [Customizable Player Models](https://modrinth.com/mod/custom-player-models) | Untested | Built in. Also shows the 3D skins of Bedrock players. |
| Mods | Fabric, Forge and NeoForge mods on the server | No | Mods that only the player needs are fine. We will build in support for more mods. |
| Plugins | Puffkin plugins (.wasm) | Works | They only get what you allow them. |
| Plugins | Bukkit, Spigot and Paper plugins (.jar) | Partly | Parts of the API are missing. Some need Java 25. |
| Plugins | Folia plugins | No | They need a Java server. |

Not on the website: last tried with the real Java 1.21.11, 26.1.2 and 26.3 (bots tried the versions before 1.21.11), Bedrock, Axiom 6.2.1 and Simple Voice Chat 2.6. Version 2.7 of the voice chat does not work yet.

## Memory

In MiB while everybody plays. BlazeFolia is our own Java server. The measurements are in [benchmarks](benchmarks/README.md).

| Situation | Puffkin | BlazeFolia |
| :-- | --: | --: |
| 5 players in a new world | 197 | 635 |
| 24 players, all far apart | 785 | 1951 |
| The same 24, exploring new land | 900 | 1966 |
| 200 players in eight towns | 665 | 1085 |
| After those 200 have left | 201 | 544 |

Measured on 2026-12-22 on a Ryzen 9 9950X3D with Ubuntu under WSL2: six logical processors for each server, a view distance of 8 and no plugins. These are single short runs with test players and a prototype, so do not plan limits with them. While 24 players explore new land, Puffkin needs more of the processor than BlazeFolia: 3.3 cores instead of 1.7.
