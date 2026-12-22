# Blazekin

Blazekin is ModLabsCC's private Rust Minecraft server for small SMPs and multi-tenant hosting. It starts from [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin/commit/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c) for Minecraft Java 26.4.1. The original source history and [GPLv3 license](LICENSE) are retained. The first Blazekin changes date to 2026-12-22.

**Experimental.** Test on disposable copies of worlds. Blazekin uses Pumpkin's native and Wasm plugin APIs. Bukkit, Paper and Folia plugins require a separate Java server such as BlazeFolia.

[Release and hosting checklist](RELEASE_CHECKLIST.md) · [Latest hosting measurements](benchmarks/2026-12-22-hosting.md)

## Build and run

Use stable Rust with Cargo and a C toolchain. The build downloads Minecraft data on first use.

```sh
cargo build --locked --release -p pumpkin
install -Dm755 target/release/pumpkin "$HOME/blazekin-test/blazekin"
cd "$HOME/blazekin-test"
./blazekin --init-settings
```

Review `pumpkin.toml` before starting `./blazekin`. Keep authentication enabled for shared servers. The Cargo package, executable output name, plugin interfaces and configuration filename retain upstream names. Existing configuration values take precedence. New configs disable upstream telemetry, release checks and server links. Java-only servers skip Bedrock key discovery.

## Hosting behavior

- Terrain generation keeps at most 2 MiB of **unused density buffer payload** per generation worker. A live calculation can allocate what it needs. Each dimension has two to eight workers based on available CPUs.
- Once generation goes idle, the scheduler uses its existing wakeups to discard cached buffers on their owning threads. This works even with players still connected.
- After the last player leaves, the Linux glibc dedicated server asks the allocator to return unused pages after three and fifteen empty samples, about one second apart. Rejoins reset the sequence. World saving, simulation and plugin timers keep running.
- See [measurements and limitations](benchmarks/README.md) before choosing a hosting quota. Keep issue reports and changes inside ModLabsCC. Upstream documentation and workflows refer to Pumpkin.

---

## Original Pumpkin project information


<div align="center">

### Pumpkin

[![CI](https://github.com/Pumpkin-MC/Pumpkin/actions/workflows/rust.yml/badge.svg)](https://github.com/Pumpkin-MC/Pumpkin/actions/workflows/rust.yml)
[![Matrix](https://img.shields.io/matrix/pumpkin:pumpkinmc.org?server_fqdn=matrix.pumpkinmc.org&fetchMode=summary&label=Matrix&logo=matrix&logoColor=ffffff&color=0DBD8B)](https://matrix.to/#/#pumpkin:pumpkinmc.org)
[![Discord](https://img.shields.io/discord/1268592337445978193.svg?label=&logo=discord&logoColor=ffffff&color=7389D8&labelColor=6A7EC2)](https://discord.gg/wT8XjrjKkf)
[![License: GPL](https://img.shields.io/badge/License-GPLv3-yellow.svg)](https://opensource.org/licenses/gpl-3-0)

[Website](https://pumpkinmc.org/) • [Download](https://pumpkinmc.org/download/) • [Docs](https://docs.pumpkinmc.org/) • [Matrix](https://matrix.to/#/#pumpkin:pumpkinmc.org) • [Discord](https://discord.gg/wT8XjrjKkf)

</div>

[Pumpkin](https://pumpkinmc.org/) is a Minecraft server built entirely in Rust, offering a fast, efficient,
and customizable experience. It prioritizes performance and player enjoyment while adhering to the core mechanics of the game.
<div align="center">

![Pumpkin Chunk Loading](./assets/pumpkin-chunk-loading.webp)

</div>

> [!IMPORTANT]
> Pumpkin is currently under heavy development.
>
> [See what needs to be done before the 1.0.0 Release](https://github.com/Pumpkin-MC/Pumpkin/issues/449)

## Quick Start

Install on Linux / macOS:

```sh
curl -sSfL https://pumpkinmc.org/install.sh | sh
```

Or grab a prebuilt binary from the [Download page](https://pumpkinmc.org/download/) (also available on [GitHub Releases](https://github.com/Pumpkin-MC/Pumpkin/releases)). See the [Quick Start guide](https://docs.pumpkinmc.org/#quick-start) and [Documentation](https://docs.pumpkinmc.org/) for setup details.

Prebuilt Linux binaries require glibc. Alpine Linux uses musl, so the binaries do not run on a standard Alpine installation. On an Alpine host with Docker, use the [official Pumpkin container image](https://docs.pumpkinmc.org/#docker), which includes a glibc-based userspace.

## Goals

- **Performance**: Leveraging multi-threading for maximum speed and efficiency.
- **Compatibility**: Supports the latest Java & Bedrock Minecraft server version while adhering to vanilla game mechanics.
- **Security**: Prioritizes security by preventing known security exploits.
- **Flexibility**: Highly configurable, with the ability to disable unnecessary features.
- **Extensibility**: Provides a foundation for plugin development.

## Features

- [x] Configuration (toml)
- [Tracking: Protocol](https://github.com/Pumpkin-MC/Pumpkin/issues/1401)
  - [x] Server Status/Ping
  - [x] Encryption
  - [x] Packet Compression
  - [x] Java Edition
  - [x] Bedrock Edition (W.I.P)
  - ...
- [Tracking: World](https://github.com/Pumpkin-MC/Pumpkin/issues/1403)
  - [x] Player Tab-list
  - [x] Scoreboard
  - [x] World Loading
  - [x] World Time
  - [x] World Borders
  - [x] World Saving
  - [x] Lighting
  - [x] Entity Spawning
  - [x] Bossbar
  - [x] Chunk Loading (Vanilla, Linear, Pump)
  - [Chunk Generation](https://github.com/Pumpkin-MC/Pumpkin/issues/36)
  - [x] Chunk Saving (Vanilla, Linear, Pump)
  - [Redstone](https://github.com/Pumpkin-MC/Pumpkin/issues/1402)
  - [x] Liquid Physics
  - ...
- [Tracking: Player](https://github.com/Pumpkin-MC/Pumpkin/issues/1405)
  - [x] Skins
  - [x] Teleport
  - [x] Movement
  - [x] Animation
  - [x] Inventory
  - [Combat](https://github.com/Pumpkin-MC/Pumpkin/issues/1404)
  - [x] Experience
  - [x] Hunger
  - [X] Off Hand
  - [X] Advancements (W.I.P)
  - [x] Eating
  - ...
- Entities
  - [x] Non-Living (Minecart, Eggs...) (W.I.P)
  - [x] Entity Effects
  - [x] Players
  - [x] Mobs (W.I.P)
  - [x] Animals (W.I.P)
  - [Entity AI](https://github.com/Pumpkin-MC/Pumpkin/issues/1406)
  - [x] Boss (W.I.P)
  - [x] Villagers (W.I.P)
  - [X] Entity Saving
- Server
  - [Plugins](https://github.com/Pumpkin-MC/Pumpkin/issues/1407)
  - [x] Query
  - [x] [Minecraft Server Management Protocol (MSMP)](https://minecraft.wiki/w/Minecraft_Server_Management_Protocol)
  - [x] Inventories
  - [x] Particles
  - [x] Chat
  - [Commands](https://github.com/Pumpkin-MC/Pumpkin/issues/15)
  - [x] Permissions
  - [x] Translations
- Proxy
  - [x] [BungeeCord](https://github.com/SpigotMC/BungeeCord)
  - [x] [BungeeGuard](https://github.com/lucko/BungeeGuard)
  - [x] [Velocity](https://github.com/PaperMC/Velocity)

<!-- Check out our [Github Project](https://github.com/orgs/Pumpkin-MC/projects/3) to see current progress. -->

## Contributions

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md)

## Communication

Consider joining [our Matrix space](https://matrix.to/#/#pumpkin:pumpkinmc.org) (or alternatively [our Discord server](https://discord.gg/wT8XjrjKkf), which is bridged with Matrix) to stay up-to-date on events, updates, and connect with other members.

## Funding

If you want to fund me and help the project, check out the [Donation Page](https://pumpkinmc.org/donate/).

## License & Attribution

* **Pumpkin Server**: Licensed under the [GNU General Public License v3.0 (GPLv3)](LICENSE).
* **Plugin API (`pumpkin-plugin-api` & `pumpkin-plugin-wit`)**: Dual-licensed under [MIT](crates/pumpkin-plugin-api/LICENSE-MIT) OR [Apache-2.0](crates/pumpkin-plugin-api/LICENSE-APACHE) for maximum flexibility when writing plugins.
* **Third-Party Assets & Data**: Bedrock mappings, protocol conversion data, and Minecraft assets are subject to their respective licenses and attribution terms. See [assets/NOTICE.md](assets/NOTICE.md) for full details.
