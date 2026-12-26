# Status for the website

[puffcube.net/puffkin](https://puffcube.net/puffkin) shows these tables and the numbers from [PARITY.md](PARITY.md). [ci/status.py](ci/status.py) reads both in every build, and the build fails if it doesn't understand them. **Everybody can read what is in here,** so write for people who run a server.

## Compatibility

"Works" needs a real client or program that tried it. "Partly" means that known things are missing. "Untested" means that it is built, but only our own tests or bots have tried it.

| Group | What | State | Details |
| :-- | :-- | :-- | :-- |
| Games | Minecraft Java 26.4.1 | Works | The version Puffkin runs. |
| Games | Minecraft Java 1.21.11 to 26.3 | Works | Join with an older version, no plugin needed. Tried with the real 1.21.11, 26.1.2 and 26.3. |
| Games | Minecraft Java 1.7.2 to 1.21.10 | Partly | Only bots have tried these. Some things look different or are missing, for example maps in 1.7. |
| Games | Minecraft Bedrock | Works | Built in, no plugin needed. Tried with the real game. |
| Mods | [Axiom](https://axiom.moulberry.com) | Works | Built in, without a plugin. Tried with Axiom 6.2.1. |
| Mods | [Simple Voice Chat 2.6](https://modrinth.com/plugin/simple-voice-chat) | Works | Built in, without a plugin. Tried with the real mod. Version 2.7 does not work yet. |
| Mods | Fabric, Forge and NeoForge mods on the server | No | Mods that only the player needs are fine. |
| Plugins | Puffkin plugins (.wasm) | Works | Made for Puffkin. They only get what you allow them. |
| Plugins | Bukkit, Spigot and Paper plugins (.jar) | Partly | Simple ones run without Java, the others need Java 25. Parts of the API are missing, so try each plugin first. |
| Plugins | Folia plugins | No | They need a Java server. |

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
