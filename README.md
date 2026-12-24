# Blazekin

Blazekin is ModLabsCC's private Rust Minecraft server for small SMPs and multi-tenant hosting. It starts from [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin/commit/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c) for Minecraft Java 26.4.1. The original source history and [GPLv3 license](LICENSE) are retained. The first Blazekin changes date to 2026-12-22. [UPSTREAM.md](UPSTREAM.md) records the last Pumpkin commit merged and every pull request taken over.

**Experimental.** Test on disposable copies of worlds. Blazekin uses Pumpkin's native and Wasm plugin APIs. [Bukkit, Spigot and Paper plugins](#bukkit-plugins) run on the Open Bukkit Layer, without a second server. Folia plugins and plugins that need Paper itself require a Java server such as BlazeFolia.

[Release and hosting checklist](RELEASE_CHECKLIST.md) · [Latest hosting measurements](benchmarks/2026-12-22-hosting.md)

## Development

ModLabsCC develops Blazekin entirely with AI. See the [development workflow](CONTRIBUTING.md) and [vanilla parity checks](INTEGRATION_TESTING.md#vanilla-parity-checks) for how changes are verified.

## Build and run

Use stable Rust with Cargo and a C toolchain. The build downloads Minecraft data on first use.

```sh
cargo build --locked --release -p pumpkin
install -Dm755 target/release/blazekin "$HOME/blazekin-test/blazekin"
cd "$HOME/blazekin-test"
./blazekin --init-settings
```

Review `blazekin.toml` before starting `./blazekin`. Keep authentication enabled for shared servers. An existing `pumpkin.toml` stays in use as long as there is no `blazekin.toml`. The Cargo packages, plugin interfaces and permission names retain upstream names. Existing configuration values take precedence. New configs disable upstream telemetry, release checks and server links. Java-only servers skip Bedrock key discovery.

## Hosting behavior

- Terrain generation keeps at most 2 MiB of **unused density buffer payload** per generation worker. A live calculation can allocate what it needs. Each dimension has two to eight workers based on available CPUs.
- Once generation goes idle, the scheduler uses its existing wakeups to discard cached buffers on their owning threads. This works even with players still connected.
- After the last player leaves, the Linux glibc dedicated server asks the allocator to return unused pages after three and fifteen empty samples, about one second apart. Rejoins reset the sequence. World saving, simulation and plugin timers keep running.
- See [measurements and limitations](benchmarks/README.md) before choosing a hosting quota. Keep issue reports and changes inside ModLabsCC. Upstream documentation and workflows refer to Pumpkin.

## Restarts without disconnects

On Linux, `/restart` or `SIGUSR2` replaces the running server with the executable installed at its path, for example after an update. Java players stay connected: their game pauses while the server saves and starts, and they do not see a loading screen.

- The process ID stays the same, so containers and service managers do not notice. With Docker, replace the executable and run `docker kill --signal USR2 <container>` instead of restarting the container.
- `/stop`, `SIGTERM` and stopping the container still disconnect everyone.
- Vanilla clients give up after 30 seconds without data, so the save and the start together have to be faster than that. The log shows how long players were paused.
- Players go through a loading screen if registries, tags, worlds or the resource pack changed, if they are dead, or if a plugin sent them raw packets.
- Open containers close, and the item on the cursor returns to the inventory.
- Bedrock players, players on an older Java version and players who are still logging in have to join again. Voice chat reconnects by itself, but its groups are gone.
- The server refuses and keeps running if the new executable is missing or cannot take over from this one.

## Voice chat

Java players with [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) 2.6.x can talk to each other without a server plugin or any setup. Voice uses UDP on the same port number as Java, so firewalls and hosts have to forward that port for UDP as well as TCP.

- `[networking.voice_chat]` in `blazekin.toml` turns voice chat off, sets how far voices carry, and controls groups and recording.
- Set `address` to use a separate UDP port. Set `public_address` if clients reach voice through another host or port, which is needed behind a proxy such as Velocity.
- The permissions `voicechat:speak`, `voicechat:listen` and `voicechat:groups` are allowed by default. A change applies within about a second.
- Tunnels that only carry TCP cannot carry voice.
- `force_voice_chat` kicks Java players without the mod. Bedrock players can still join.
- In offline mode the voice key is sent unencrypted, so others on the network path can listen in. The 2.6 protocol also does not verify a client's address before it connects.
- Version 2.7 of the mod uses a different protocol and is not supported yet. Neither are plugins and addons that use the mod's server API.

### Voice behind DDoS protection

Give voice its own UDP port, let the protection service forward to it, and tell clients the address of the service:

```toml
[networking.voice_chat]
address = "0.0.0.0:26258"
public_address = "voice.example.com:20425"
```

Allow only the service to reach the voice port in your firewall. The server logs an error and falls back to the address players joined with if `public_address` is not a host, `host:port` or port.

### Settings from the Simple Voice Chat plugin

These settings have the same name and meaning as in `voicechat-server.properties`: `whisper_distance`, `codec`, `mtu_size`, `tcp_rate_limit`, `keep_alive`, `allow_recording`, `spectator_interaction`, `spectator_player_possession`, `force_voice_chat`, `login_timeout` and `allow_pings`. The others differ:

| Plugin | Blazekin |
| --- | --- |
| `port`, `bind_address` | `address`, for example `"0.0.0.0:26258"`. Leave it out to share the Java port. |
| `voice_host` | `public_address` |
| `max_voice_distance` | `max_distance` |
| `enable_groups` | `groups` |
| `broadcast_range` | Not needed. Voice is sent to everyone within the voice distance. |
| `threaded_server_support` | Not needed. |

## Bukkit plugins

Put Bukkit, Spigot or Paper plugin jars into `plugins/`. They run on the [Open Bukkit Layer](https://github.com/hthoene/open-bukkit-layer), which implements the plugin API on top of Blazekin inside the same process.

- Java 25 or newer has to be installed, on the `PATH` or in `JAVA_HOME`. The container image has no Java. Without a plugin jar no Java starts and nothing is downloaded.
- Simple plugins need no Java: when Blazekin knows everything that all jars in `plugins/` use, it converts them to Wasm at the start. One jar that needs Java makes all of them run on the layer, because plugins on both sides could not see each other. The log says which way was chosen and names what kept a jar from being converted. So far the known part covers commands, scheduled tasks, messages, players, blocks and worlds, and the events around them. Plugins with configuration files, items or menus still need Java. Set `convert = false` under `[plugins.bukkit]` in `blazekin.toml` to always use Java.
- The first start with a plugin jar that needs Java downloads the layer into `plugins/openbukkit/` and checks its SHA-256. The layer then downloads its libraries. Set `download_layer = false` under `[plugins.bukkit]` in `blazekin.toml` to install it by hand instead, or `enabled = false` to ignore plugin jars.
- Plugins that use Minecraft's own classes (NMS) need Mojang's server jar, which also has the English texts of translated messages. It is downloaded from Mojang into `plugins/openbukkit/minecraft/`. Set `download_minecraft = false` to go without it.
- `plugins/openbukkit/config.toml` limits the memory of the Java part with `max-heap` and chooses its garbage collector with `gc`.
- Plugins read some settings from `server.properties`. Blazekin writes its own values into that file when the first plugin jar loads and leaves the other lines alone. Changing the file does not change the server.
- Players stay connected through a [restart](#restarts-without-disconnects) with Bukkit plugins too. The plugins start anew and see those players join again.
- All plugin code runs on one thread of its own, which is the main thread as far as plugins can tell. The tick waits for the events that plugins listen to and for the tasks they schedule.
- Not every part of the API works yet. Structures, raids, loot tables, mob goals, maps, trading and anvil menus, dialogs, world creation, chunk events and recipes for furnaces and brewing stands do not. A plugin that asks for them gets an error in the log.

## License & Attribution

Blazekin builds on the work of the [Pumpkin contributors](https://github.com/Pumpkin-MC/Pumpkin/graphs/contributors). The [original project documentation](https://github.com/Pumpkin-MC/Pumpkin/blob/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c/README.md) describes the upstream server.

* **Pumpkin Server**: Licensed under the [GNU General Public License v3.0 (GPLv3)](LICENSE).
* **Plugin API (`pumpkin-plugin-api` & `pumpkin-plugin-wit`)**: Dual-licensed under [MIT](crates/pumpkin-plugin-api/LICENSE-MIT) OR [Apache-2.0](crates/pumpkin-plugin-api/LICENSE-APACHE) for maximum flexibility when writing plugins.
* **Third-Party Assets & Data**: Bedrock mappings, protocol conversion data, and Minecraft assets are subject to their respective licenses and attribution terms. See [assets/NOTICE.md](assets/NOTICE.md) for full details.
