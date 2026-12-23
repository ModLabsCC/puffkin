# Blazekin

Blazekin is ModLabsCC's private Rust Minecraft server for small SMPs and multi-tenant hosting. It starts from [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin/commit/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c) for Minecraft Java 26.4.1. The original source history and [GPLv3 license](LICENSE) are retained. The first Blazekin changes date to 2026-12-22.

**Experimental.** Test on disposable copies of worlds. Blazekin uses Pumpkin's native and Wasm plugin APIs. Bukkit, Paper and Folia plugins require a separate Java server such as BlazeFolia.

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

## Voice chat

Java players with [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) 2.6.x can talk to each other without a server plugin or any setup. Voice uses UDP on the same port number as Java, so firewalls and hosts have to forward that port for UDP as well as TCP.

- `[networking.voice_chat]` in `blazekin.toml` turns voice chat off, sets how far voices carry, and controls groups and recording.
- Set `address` to use a separate UDP port. Set `public_address` if clients reach voice through another host or port, which is needed behind a proxy such as Velocity.
- The permissions `voicechat:speak`, `voicechat:listen` and `voicechat:groups` are allowed by default. A change applies within about a second.
- Tunnels that only carry TCP cannot carry voice.
- In offline mode the voice key is sent unencrypted, so others on the network path can listen in. The 2.6 protocol also does not verify a client's address before it connects.
- Version 2.7 of the mod uses a different protocol and is not supported yet. Neither are plugins and addons that use the mod's server API.

## License & Attribution

Blazekin builds on the work of the [Pumpkin contributors](https://github.com/Pumpkin-MC/Pumpkin/graphs/contributors). The [original project documentation](https://github.com/Pumpkin-MC/Pumpkin/blob/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c/README.md) describes the upstream server.

* **Pumpkin Server**: Licensed under the [GNU General Public License v3.0 (GPLv3)](LICENSE).
* **Plugin API (`pumpkin-plugin-api` & `pumpkin-plugin-wit`)**: Dual-licensed under [MIT](crates/pumpkin-plugin-api/LICENSE-MIT) OR [Apache-2.0](crates/pumpkin-plugin-api/LICENSE-APACHE) for maximum flexibility when writing plugins.
* **Third-Party Assets & Data**: Bedrock mappings, protocol conversion data, and Minecraft assets are subject to their respective licenses and attribution terms. See [assets/NOTICE.md](assets/NOTICE.md) for full details.
