<h1 align="center">
  <a href="https://puffcube.net/puffkin"><img src="docs/header.svg" width="100%" alt="Puffkin, the Minecraft server for hosts and networks"></a>
</h1>

**Puffkin runs Minecraft Java 26.4.1 as one fast, native program, written in Rust.** Bedrock players and older Java versions join the same world. Voice chat, Axiom, resource packs and plugins are built in.

[Website](https://puffcube.net/puffkin) · [Docs](https://puffcube.net/puffkin/docs) · [Download](#download-and-build) · [Contribute](#contributing) · [What works](STATUS.md) · [Parity](PARITY.md) · [Benchmarks](benchmarks/servers.md)

> [!WARNING]
> Puffkin is experimental. Try it on a copy of your world.

## Goal

**Puffkin is to become the ultimate Minecraft server for server hosts and network owners.** We are both ourselves and bring our own servers and networks to life with it, so it is made by creators, for creators. The gameplay of vanilla is the base. This is what should set Puffkin apart from other server software:

| Goal | What it means | Where we are |
| :-- | :-- | :-- |
| **Speed** | A server is ready before anybody has to wait for it, and keeps 20 ticks per second when it is full. | [Compared with other servers](benchmarks/servers.md) |
| **Next to no resources** | A server without players costs almost nothing, so one machine can hold many. What nobody uses takes no memory and no CPU. | [Hosting behavior](#hosting-behavior), [measurements](benchmarks/servers.md) |
| **Scalability** | The same program runs a server for five friends, a full event and the servers of a network. | Supports the proxies Velocity and BungeeCord. Players can [change the server](#from-one-server-to-another) without a new connection. How many players one survival world can take is not known yet. |
| **Integrations** | What most hosts and networks need is built in and works without setup. | Older Java versions, Bedrock, [voice chat](#voice-chat), [Axiom](#axiom), [resource packs](#resource-packs), and a part of the [Bukkit API](#bukkit-plugins) |
| **Custom content** | Owners add content of their own, and players join with the normal game. | [Items, blocks, mobs, enchantments, biomes and dimensions](docs/superpowers/specs/2026-12-29-plugin-content.md) from plugins and data packs. Java players see new blocks and mobs without a mod, and Bedrock players get real ones. With [our Fabric mod](client-mod/README.md), blocks are real on Java too. |
| **Map makers** | Building, moving and testing a map needs no other server. | [Axiom](#axiom) and [schematics](#schematics) |

[AGENTS.md](AGENTS.md#goal) says how this decides what we build.

## Download and build

[Download the newest release](https://github.com/ModLabsCC/puffkin/releases/latest) for Linux on x86-64. Every change to the server that passes our tests is a new release. Unpack `puffkin-X64-Linux.tar.gz` in a folder of its own:

```sh
tar -xzf puffkin-X64-Linux.tar.gz
./puffkin --init-settings
```

We sign every release. To check a download, put its `.minisig` file next to it and run [minisign](https://jedisct1.github.io/minisign/) with our [public key](crates/puffkin/release.pub):

```sh
minisign -Vm puffkin-X64-Linux.tar.gz -P RWSk/a5sCBQYu52qXX0SvN+Akc62PvM7cnycD7Ut95WWpsYGxPOgegQz
```

To build it yourself, use stable Rust with Cargo and a C toolchain. The build downloads Minecraft data on first use.

```sh
cargo build --locked --release -p puffkin
install -Dm755 target/release/puffkin "$HOME/puffkin-test/puffkin"
cd "$HOME/puffkin-test"
./puffkin --init-settings
```

Review `puffkin.toml` before starting `./puffkin`. Keep authentication enabled for shared servers. Builds from ModLabsCC report [crashes](#crash-reports) to us, your own don't. The server sends no other telemetry. Releases ask GitHub once a day whether there is a [new one](#updates). When a Bedrock player joins with a new skin, their login data goes to the service that [converts their skin](#bedrock-skins). New configs turn server links off. Java-only servers skip Bedrock key discovery.

## Contributing

Everybody can help, with code, bug reports, ideas, or by trying Puffkin with real players.

- **Found a bug?** [Open an issue](https://github.com/ModLabsCC/puffkin/issues/new/choose). Please report [security problems](SECURITY.md) privately.
- **Looking for something to do?** [PARITY.md](PARITY.md) lists where Puffkin still differs from vanilla, and [STATUS.md](STATUS.md) what doesn't work yet.
- **Changing the code?** [CONTRIBUTING.md](CONTRIBUTING.md) says how a change gets in. [AGENTS.md](AGENTS.md) shows where things are and which rules apply.

We develop Puffkin entirely with AI. Changes by people are just as welcome, and all of them go through the same [checks](INTEGRATION_TESTING.md#vanilla-parity-checks).

## Hosting behavior

- Terrain generation keeps at most 2 MiB of **unused density buffer payload** per generation worker. A live calculation can allocate what it needs. All dimensions share up to 16 low-priority workers, one for each available CPU. With a CPU quota, one CPU is left to the tick.
- Once generation goes idle, the scheduler uses its existing wakeups to discard cached buffers on their owning threads. This works even with players still connected.
- After the last player leaves, the Linux glibc dedicated server asks the allocator to return unused pages after three and fifteen empty samples, about one second apart. Rejoins reset the sequence. World saving, simulation and plugin timers keep running.
- See the [measurements and their limits](benchmarks/servers.md#reading-the-numbers) before choosing a hosting quota, and the [checklist for releases and hosting](RELEASE_CHECKLIST.md) for what is still open.

## Pelican

[tools/pelican/egg-puffkin.yaml](tools/pelican/egg-puffkin.yaml) is an egg for the [Pelican](https://pelican.dev) panel. Import the file under **Eggs** in the admin area. It installs the [newest release](https://github.com/ModLabsCC/puffkin/releases/latest) and checks its SHA-256.

- To update, use [`/update`](#updates) or reinstall the server. Worlds, plugins and settings stay.
- To install another build, set `Download URL` to the address of its `.tar.gz`. The running server gets that address as an environment variable, so plugins can read it.
- The panel writes the port, the player slots, the server list text and the Bedrock settings into `puffkin.toml` at every start. Change those in the panel and everything else in the file.
- Bedrock is off at first. It needs an additional allocation, with its port in `Bedrock port`.
- Bukkit plugins that need Java only run with the Java 25 image, which is the default.

## Crash reports

When a build from ModLabsCC crashes, it sends a report to our Sentry at `mike.flwc.cc`. The log says so at the first start. A server that you build yourself sends nothing, unless you set `dsn`. For a panic or a tick that hangs, every build also writes the full report to `crash-reports/`. While the server runs normally, it only sends a report when a Bedrock client rejects a packet.

- A report has the panic message or the kind of crash, the stack trace, where in the code it happened, the version and commit, the operating system and the processor architecture. It also says what the server was doing: uptime, TPS, the slowest ticks and what took the time, CPU, RAM and free storage, and how many players, entities and chunks each world had. Sentry also sees the IP address of the server. The host name, logs, chat, worlds, settings and player data are not included, but a panic message can quote the value that caused it.
- On Linux, crashes that are no panics are reported too, such as a stack overflow. If the system kills the server, for example because the memory is full, it cannot report anything.
- A server that hangs is reported too: when a single tick takes longer than 15 seconds, it writes what every thread is doing to `crash-reports/` and sends that with the report, usually once an hour at most. If the tick ends after all, the server goes on. Otherwise it [restarts itself](#when-the-server-hangs).
- A Bedrock client that rejects a packet leaves the game. The report has the packet's ID and what the client says about it, at most once per packet ID until the server restarts, and never the player.
- To turn reports off, set `enabled = false` under `[sentry]` in `puffkin.toml` and restart the server.
- `lag = true` also reports lag. Whenever [automatic profiling](PROFILING.md) records a profile, Sentry gets the slowest functions, phases, entities and blocks from it. This is off by default.
- Hosts can tell their servers apart: `environment`, `user` and `[sentry.tags]` are added to every report, and `dsn` sends reports to another Sentry project.
- If Sentry cannot be reached, a crashed server stops a few seconds later than it would otherwise.

## Updates

`/update` installs the newest [release](https://github.com/ModLabsCC/puffkin/releases) and restarts the server [without disconnecting Java players](#restarts-without-disconnects). A minute after the start and then once a day, the server looks for a new release and tells you about it in the console.

- **By itself:** with `automatic = true` under `[updates]` in `puffkin.toml`, it installs a new release as soon as nobody is online.
- Only programs with [our signature](#download-and-build) are installed, and only if they run on your system.
- The program before the update stays next to the new one as `puffkin.old`. To go back, stop the server and rename it to `puffkin`. A newer Puffkin may have changed the worlds so that an older one cannot read them, so keep backups.
- The user that runs the server needs to be allowed to write to the folder of the program.
- `enabled = false` turns all of this off, for example on a host that replaces the program itself.
- Programs you built yourself don't update themselves.

## Restarts without disconnects

On Linux, `/restart` or `SIGUSR2` replaces the running server with the executable installed at its path, for example after an update. Java players stay connected: their game pauses while the server saves and starts, and they do not see a loading screen.

- The process ID stays the same, so containers and service managers do not notice. With Docker, replace the executable and run `docker kill --signal USR2 <container>` instead of restarting the container.
- `/stop`, `SIGTERM` and stopping the container still disconnect everyone.
- Vanilla clients give up after 30 seconds without data, so the save and the start together have to be faster than that. The log shows how long players were paused.
- Players go through a loading screen if registries, tags, worlds or resource packs changed, if they are dead, or after some [raw packets](docs/seamless-transfer.md#raw-packets) of plugins.
- Open containers close, and the item on the cursor returns to the inventory. The editor of [Axiom](#axiom) closes too, but keeps its history and clipboard.
- Bedrock players, players on an older Java version and players who are still logging in have to join again. Voice chat reconnects by itself, but its groups are gone.
- The server refuses and keeps running if the new executable is missing or cannot take over from this one.

### When the server hangs

A server counts as crashed when a single tick takes longer than a minute, like in vanilla. On Linux, Puffkin then restarts itself:

- It saves first and takes the Java players along, as `/restart` does.
- If the hanging tick blocks that for another minute, the server restarts anyway. Everyone has to join again, and the worlds and players are as in the last autosave.
- If it hangs again within ten minutes, it saves and stops with exit code 1 instead. Other systems do that the first time, because a program cannot replace itself there.
- `max_tick_time` in `puffkin.toml` changes the minute, in milliseconds. The [crash report](#crash-reports) comes after a quarter of it. `-1` turns both off.

## From one server to another

Java players of a network can go to another Puffkin server over the connection they already have, without a new login and without loading the same packs again. If the worlds have the same name and type, there is no loading screen either. Plugins can cover the switch with an animation of their own. Behind Velocity or BungeeCord, this needs no setup, but players see a loading screen. Between servers on one Linux machine, it needs nothing but a shared secret. On several machines, it needs something in front of them that can lead a connection elsewhere. [How to set it up, and what a host has to build](docs/seamless-transfer.md)

Without it, players go with the transfer packet of the game.

## Resource packs

Put resource packs for Java players as `.zip` files into `resource_packs/`, next to `puffkin.toml`. Players are asked to download them when they join. No web server is needed.

- With several packs, a pack goes on top of those whose file names sort before it. Names like `1-base.zip` and `2-seasonal.zip` make the order clear. Clients before 1.20.3 can only have one server pack and get the top one. Clients before 1.8 get none.
- New, changed and removed files count from the next player who joins. No restart is needed.
- A client that cannot use one of the packs drops all of them. The server therefore leaves out files without a readable `pack.mcmeta` at the top level of the zip file and packs over 250 MiB, and says so in the log.
- `force` and `prompt_message` under `[resource_pack.java]` in `puffkin.toml` apply to all packs. The pack in `url` still works and is below those in the folder.
- Clients download over HTTP from the Java port, at the address they joined with. Anyone who can reach the port and knows a file name can download the pack.
- Set `folder_url` if clients cannot reach the server like that, for example behind Velocity, BungeeCord or protection that only lets Minecraft through. It is the address of a web server with the same files, or of a proxy to the Java port. A pack `my.zip` is then downloaded from `<folder_url>/my.zip`.
- Players who are transferred to another Puffkin server keep the packs that both servers have, wherever each of them comes from. They only load what is missing there, and lose what does not belong there. Whoever comes from a server of another kind loses its packs and gets all of yours.
- Packs for Bedrock players are in the same folder but still have to be listed under `[resource_pack.bedrock]`.
- Bedrock players are also offered a small pack that the server makes itself. It shows [displays](docs/bedrock-displays.md), the pictures of custom items and blocks, and the models of added mobs.

### Packs from PackForge or a link

Packs can also stay where they are built. List them in `puffkin.toml`, the top one first:

```toml
[[resource_pack.packs]]
packforge = "my-pack"
required = true

[[resource_pack.packs]]
url = "https://example.com/pack.zip"
bedrock_url = "https://example.com/pack.mcpack"
```

- `packforge` is the name of a pack on [PackForge](https://packforge.cc). Java and Bedrock players each get the build for their game. No plugin is needed. `packforge_url` under `[resource_pack]` is for a PackForge of your own.
- The server looks for new versions every 30 seconds and offers them to Java players who are already in the game. Bedrock players get them the next time they join.
- Items that get another look from a PackForge pack have it for Bedrock players too, through the item mappings that PackForge makes with its Bedrock build. [What is missing](docs/bedrock-displays.md#items-from-packforge)
- `url` needs no hash, because the server downloads the pack once to work it out. Set `sha1` to skip that. The server only notices another file behind the same link if its web server sends an `ETag` or `Last-Modified` header, or after `/resourcepack reload`.
- These packs go below those in `resource_packs/`. If a pack cannot be looked up, players get the version found last, and the log says why.
- `list_url` is the address of a JSON list with more packs. Hosts use it to give several servers the same packs.
- `/resourcepack` shows the packs of the server, `/resourcepack reload` looks for new versions right away, and `/resourcepack send <players>` offers the packs again. The permission is `puffkin:command.resourcepack`.

## Voice chat

Java players with [Simple Voice Chat](https://modrinth.com/plugin/simple-voice-chat) 2.6.x can talk to each other without a server plugin or any setup. Voice uses UDP on the same port number as Java, so firewalls and hosts have to forward that port for UDP as well as TCP.

- `[networking.voice_chat]` in `puffkin.toml` turns voice chat off, sets how far voices carry, and controls groups and recording.
- Set `address` to use a separate UDP port. Set `public_address` if clients reach voice through another host or port, which is needed behind a proxy such as Velocity.
- The permissions `voicechat:speak`, `voicechat:listen` and `voicechat:groups` are allowed by default. A change applies within about a second.
- Tunnels that only carry TCP cannot carry voice.
- `force_voice_chat` kicks Java players without the mod. Bedrock players can still join.
- In offline mode the voice key is sent unencrypted, so others on the network path can listen in. The 2.6 protocol also does not verify a client's address before it connects.
- Version 2.7 of the mod uses a different protocol and is not supported yet. Neither are plugins and addons that use the mod's server API.
- Puffkin's own plugins can let players hear each other at any distance, such as a team or a phone call, mute them, and see who is connected and who speaks. [`voice_chat`](crates/puffkin-plugin-api/src/voice_chat.rs) shows how.
- Such a channel can reach over all servers of a network, so that a team keeps talking while its players are on different servers, and the mod can show it like one of its groups. [How to connect the servers](docs/shared-voice-channels.md)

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

| Plugin | Puffkin |
| --- | --- |
| `port`, `bind_address` | `address`, for example `"0.0.0.0:26258"`. Leave it out to share the Java port. |
| `voice_host` | `public_address` |
| `max_voice_distance` | `max_distance` |
| `enable_groups` | `groups` |
| `broadcast_range` | Not needed. Voice is sent to everyone within the voice distance. |
| `threaded_server_support` | Not needed. |

## Plugins

Plugins for Puffkin are WebAssembly components or native libraries, built with its own [plugin API](crates/puffkin-plugin-api). [Your first plugin](https://puffcube.net/puffkin/docs/first-plugin) shows how to start.

Puffkin compiles each WebAssembly plugin at its first start and keeps the result in `plugins/cache`. Several servers can share it instead, so that a new server with big plugins starts as fast as one that has run before:

```sh
./puffkin --compile-plugins /srv/compiled plugins/*.wasm   # starts no server
./puffkin --shared-plugin-cache /srv/compiled
```

- Servers only read the folder. A plugin that is not in there gets compiled as usual.
- Compiled plugins only work with the same version of Puffkin and on the same kind of processor. Run the command again after an update.
- **They run without the sandbox for plugins.** Let nobody write to the folder who may not control the servers.
- Running servers have the files open. Delete or replace them whenever you like, but never write into one, because that can crash the servers. The command above does it right.

## Bukkit plugins

Put Bukkit, Spigot or Paper plugin jars into `plugins/`. They run on the [Open Bukkit Layer](https://github.com/hthoene/open-bukkit-layer), which implements the plugin API on top of Puffkin inside the same process.

- Java 25 or newer has to be installed, on the `PATH` or in `JAVA_HOME`. Without a plugin jar no Java starts and nothing is downloaded.
- Simple plugins need no Java: when Puffkin knows everything that all jars in `plugins/` use, it converts them to Wasm at the start. One jar that needs Java makes all of them run on the layer, because plugins on both sides could not see each other. The log says which way was chosen and names what kept a jar from being converted. So far the known part covers commands, scheduled tasks, messages, players, blocks and worlds, and the events around them. Plugins with configuration files, items or menus still need Java. Set `convert = false` under `[plugins.bukkit]` in `puffkin.toml` to always use Java.
- The first start with a plugin jar that needs Java downloads the layer into `plugins/openbukkit/` and checks its SHA-256. The layer then downloads its libraries. Set `download_layer = false` under `[plugins.bukkit]` in `puffkin.toml` to install it by hand instead, or `enabled = false` to ignore plugin jars.
- Plugins that use Minecraft's own classes (NMS) need Mojang's server jar, which also has the English texts of translated messages. It is downloaded from Mojang into `plugins/openbukkit/minecraft/`. Set `download_minecraft = false` to go without it.
- `plugins/openbukkit/config.toml` limits the memory of the Java part with `max-heap` and chooses its garbage collector with `gc`.
- Plugins read some settings from `server.properties`. Puffkin writes its own values into that file when the first plugin jar loads and leaves the other lines alone. Changing the file does not change the server.
- Permission plugins such as LuckPerms also decide about Puffkin's own permissions, for example `voicechat:speak`, `axiom.default` or `minecraft:command.time`.
- Players stay connected through a [restart](#restarts-without-disconnects) with Bukkit plugins too. The plugins start anew and see those players join again.
- All plugin code runs on one thread of its own, which is the main thread as far as plugins can tell. The tick waits for the events that plugins listen to and for the tasks they schedule.
- Folia plugins and plugins that need Paper itself still need a Java server.
- Not every part of the API works yet. Structures, raids, loot tables, mob goals, maps, trading and anvil menus, dialogs, world creation, chunk events and recipes for furnaces and brewing stands do not. A plugin that asks for them gets an error in the log.

## Placeholders

Texts can have placeholders such as `%player_name%`. Each player sees the value for them, on Java and on Bedrock. It makes no difference whether a command, a data pack or a plugin has set the text.

- What stays on the screen gets new values within about a second: the tab list, the sidebar and other scoreboards, teams, boss bars, the names of entities, text displays, signs, and the names and lore of items in inventories and trades. The server only asks for placeholders that somebody sees.
- Titles, the action bar, the titles of containers and kick messages have the values from when they were sent.
- `/tellraw` and names in the messages of the game, for example when somebody dies, are filled in as well. The other chat is not, so a plugin calls `placeholders::fill` for its own messages.
- What players write themselves always stays as it is: chat, signs, books and names from an anvil.

- The server has these: `%player_name%`, `%player_displayname%`, `%player_uuid%`, `%player_ping%`, `%player_world%`, `%player_x%`, `%player_y%`, `%player_z%`, `%player_health%`, `%player_level%`, `%player_gamemode%`, `%server_online%`, `%server_max_players%`, `%server_tps%` and `%server_version%`.
- Plugins add more with [`placeholders`](crates/puffkin-plugin-api/src/placeholders.rs). Their names start with the name of the plugin, as in `%shop_balance%`, and some take an argument, as in `%shop_top_3%`.
- Data packs add more with files. `data/shop/placeholder/coins.json` is a text component for `%shop_coins%`, for example `{"score":{"name":"*","objective":"coins"}}`, where `*` is the player who reads it. It can have placeholders of plugins and the server, but none of data packs.
- If several have a placeholder with the same name, the data pack counts before the plugin, and the plugin before the server. So a data pack can also change how the others look.
- `/placeholder list` shows all names, and `/placeholder parse <player> <text>` shows a text the way that player would get it. The permission is `puffkin:command.placeholder`.
- A placeholder without a value stays as it is written, and so do placeholders in a value.

## How items look

Descriptions of items are gray instead of purple and italic. `[item_text]` in `puffkin.toml` has settings for that and for the colors of names, and `style = "vanilla"` brings back the look of the original game. Texts that have a color of their own keep it.

Plugins can change how items look to each player with [`item_looks`](crates/puffkin-plugin-api/src/item_looks.rs): more lines below the description, another name, a color for the name, a frame from a resource pack, or fewer lines from the game.

- The items themselves stay as they are, also in the saved world. A log with a line from a plugin still stacks with every other log, and taking an item in creative mode leaves nothing in it.
- It works for every item that a player sees in an inventory, a container, a trade, a recipe or a message, and for those on the ground. Buttons in the menus of plugins stay as they are, unless a plugin asks for those too.
- Not changed are items in item frames and in the hands of others, what a trade costs, and the icons of advancements and dialogs.
- Bedrock players see it too, except in trades and recipes. Their game has no frames and always shows the lines of the game. A color for the name of an item needs the English language there, unless the plugin also sets the name.

## Menus on a key

Since 1.21.6, Java Edition has a key for quick actions, which is G unless the player changed it. A plugin decides with [`set_quick_actions`](crates/puffkin-plugin-api/src/java_dialog.rs) what it opens for each player, and `set_pause_screen_additions` does the same for a button on the pause screen.

- They open dialogs, which come from a data pack or which the plugin registers while the server starts. A game only learns dialogs when it joins, so later ones are refused.
- What the key opens can change at any time, without joining again. It stays until the player leaves.
- The game opens these dialogs by itself and doesn't tell the server. The plugin hears about it when the player presses a button.
- For [a switch without a loading screen](#from-one-server-to-another), both servers need the same dialogs with the same names.
- Nothing happens for Bedrock players and for older games. `has_quick_actions_key` tells the plugin who has the key.

## Services for plugins

Plugins can use something that you run yourself, such as the API of your hosting platform or a database with an HTTP interface. Give it a name in `puffkin.toml`:

```toml
[plugins.services.my_cloud]
address = "http://127.0.0.1:8080/network"
permission = "my_cloud.network"
description = "Lets the plugin see and change the network of this server."
secret = "a long random text"
```

- A plugin that wants the service asks for its permission. The console shows your description, and `allowed_permissions` and `blocked_permissions` under `[plugins]` work as for every other one.
- **WebAssembly plugins don't get to the address in any other way,** also not with the permission for web requests. If the service runs on this machine, that is true for all addresses of the machine with this port.
- Your service sees in `Puffkin-Plugin` which plugin asks, and in `Puffkin-Secret` that the request really comes from your server. Plugins can't change or read either of them. Keep the secret out of everything that they can read.
- Paths of a plugin always stay below the address. To give two plugins different rights, set up two services with different paths and permissions.
- Native plugins and `.jar` plugins on Java are not in a sandbox, so nothing stops them from reading the secret. Only install those that you trust with it.
- With `after_save_all = "/saved"`, Puffkin itself asks this path with `POST` after somebody typed `/save-all`, for example so that the service makes a copy of the world. It gets `{"by": {"id": "…", "name": "…"}}`, or `null` for the console, and your secret but no `Puffkin-Plugin`. If it answers with `{"message": "…"}`, whoever saved reads that.
- The servers read the services at the start. Plugins use them with [`services`](crates/puffkin-plugin-api/src/services.rs).

## Solid models

Displays show any model at any place, but players walk through it. With [`SolidBoxes`](crates/puffkin-plugin-api/src/solid_boxes.rs), a plugin makes it solid: a statue, a machine, a door that opens, or a bridge that doesn't fit the blocks.

- The boxes have any size from 1/16 of a block on. They can be anywhere, also between two blocks, and can move and change at any time.
- Players, mobs, items and projectiles stop at them. Mobs walk around and over them.
- The plugin hears which box a player clicked, or an arrow hit.
- They have no slopes and don't turn. Players can't click or break blocks behind them, and light, water and explosions go through.
- Nothing has to be installed. The game gets invisible shulkers for them, so thin and long boxes cost more than thick ones, and there is a limit for each box.
- Bedrock players get them too, but nobody has tested that with the real game yet.

## Paths for plugins

With [`PathFinder`](crates/puffkin-plugin-api/src/path.rs), a plugin finds the way from one place to another: for a trail that leads players to a shop, a pet that walks by itself, or to know how long a race takes.

- It is the A* path finding of mobs, with the shortest path instead of a quick one. It goes around walls, over steps and through doors, and swims if that is shorter.
- The plugin gets the places where the path turns. Between them, it is straight.
- It runs beside the ticks of the server. If nothing leads there, it says so and ends as close as possible.
- Blocks of chunks that are not loaded are missing. For far places, load the chunks first.

## Harder and softer blocks

Plugins decide how long a block takes to break and which tools are right for it, with [`BreakingRule`](crates/puffkin-plugin-api/src/breaking.rs): a machine that only comes off with an iron pickaxe, harder stone in one world, or a drill for obsidian.

- A rule is for one position, or for every block of a type in a world. All other blocks stay as they are.
- Enchantments, Haste, water and the attributes of the player count as always. Players with other tools are slower, get nothing, or can't break the block at all.
- The item in the hand can be a tool of its own, with any speed and level. Commands and data packs can make one too.
- Java players see the cracks as always. Barriers show none, because they are invisible. Blocks that usually break at once, such as grass, disappear for a moment before they come back.
- In games before 1.20.5, harder blocks also come back until the time is over.
- The rules work for Bedrock players too, but nobody has tested that with the real game yet.

## Chests under other blocks

As in the game, a chest stays shut while a solid block is on top of it. Plugins often put a barrier where they show a machine or a table with displays, and the chest below it can't be opened either. A data pack or a plugin with one can change that for any block, with the tag `data/puffkin/tags/block/chests_open_below.json`:

```json
{"values": ["minecraft:barrier"]}
```

It counts for chests, trapped chests, copper chests and ender chests, and only on this server.

## Schematics

Operators can place files from Litematica (`.litematic`) and WorldEdit (`.schem`) without a mod or plugin. Put them into the folder `schematics` next to `puffkin.toml`. New files need no restart.

- `/schematic list` shows all files, with a button for a preview. `/schematic preview <name>` shows one where you stand. Only you see it, and the world stays as it is until you place it.
- The chat has buttons to place, move, turn and flip the preview. By default, the air of a schematic replaces blocks of the world too.
- `/schematic paste <name> [<position>] [<rotation>] [<mirror>] [without_air]` places a file at once, also from the console. The position is the lowest corner. Containers keep their items, and farms continue where they were saved.
- `/schematic undo` takes back the last paste, up to 10 times in a row until you leave.
- The permission is `puffkin:command.schematic`. Files from before Minecraft 1.13 don't work, and Bedrock players see no preview.

## Axiom

Players with the [Axiom](https://axiom.moulberry.com) mod can edit worlds without another plugin. The server part is built in and does the same as AxiomPaperPlugin 6.0.1. Remove that plugin if a server still has it.

- Operators can use everything. Other players need permissions, with the same names as in the plugin: `axiom.default` for building, plus `axiom.entity.*`, `axiom.blueprint.*`, `axiom.annotation.*` and `axiom.build_dangerous.*` if they should have those too. `axiom.all` includes everything. A permission set to false takes away single tools, for example `axiom.tool.script_brush`.
- The settings are in `[axiom]` in `puffkin.toml`. `enabled = false` turns Axiom off. `blueprint_sharing`, `annotations` and `show_markers` are off at first, as in the plugin.
- Shared blueprints are in `axiom/blueprints` and heightmaps (PNG files) in `axiom/heightmaps`, both next to `puffkin.toml`. New files need no restart, but players only see them after they join again.
- It works with every version of Axiom since 1.2.4 and with every Minecraft version those exist for, from 1.20 on. Blocks, block entities, entities and blueprints are translated in both directions. A block that the player's version doesn't have looks like another one there, so copying it copies the other one.

## Bedrock skins

Bedrock players see the skins and capes of Java players, and Java players see the skins of Bedrock players. No plugin is needed.

- Java only shows skins that Mojang signed, so the ModLabs API converts the skin of a Bedrock player who joins with a new one. For this, it gets the login data that the player's Xbox account signed. Puffkin does not save or log that data.
- `[networking.bedrock.skins]` in `puffkin.toml` turns this off with `enabled = false`, or uses another API with `api_url`. Use only one you trust.
- Without `online_mode` for Bedrock, Java players see a default skin instead.
- Java players with the mod [Customizable Player Models](https://modrinth.com/mod/custom-player-models) also see the 3D shape of Bedrock skins, and the models of other players with the mod. Set `cpm_models = false` if a plugin of that mod runs on the server.
- When Bedrock players change their skin in the game, other Bedrock players and those with the mod see it right away. Everyone else sees it after the player joins again.
- The server downloads the skins of Java players from Mojang and warns in its log if it can't. Behind a firewall it can get everything from another address: `url` in `[networking.java.authentication.textures]`, and `api_url` and `persona_url` in `[networking.bedrock.skins]`.
- Converted skins are saved in `cache/bedrock-skins`. Delete the folder to convert all of them again.

## License & Attribution

Puffkin began on 2026-12-22 as a hard fork of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin/commit/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c) and builds on the work of the [Pumpkin contributors](https://github.com/Pumpkin-MC/Pumpkin/graphs/contributors). It keeps their history and license. Nothing is merged from there any more, and [UPSTREAM.md](UPSTREAM.md) lists the last commit and every pull request we took over. [Everybody who built it](https://puffcube.net/puffkin/contributors) is on our website, with the parts they worked on. The [original project documentation](https://github.com/Pumpkin-MC/Pumpkin/blob/c0763a5a3c7e804148ee133fef6ce48b6b2dc11c/README.md) describes the server it started from.

* **Puffkin Server**: Licensed under the [GNU General Public License v3.0 (GPLv3)](LICENSE).
* **Plugin API (`puffkin-plugin-api` & `puffkin-plugin-wit`)**: Dual-licensed under [MIT](crates/puffkin-plugin-api/LICENSE-MIT) OR [Apache-2.0](crates/puffkin-plugin-api/LICENSE-APACHE) for maximum flexibility when writing plugins.
* **Axiom (`puffkin-axiom`)**: Based on [AxiomPaperPlugin](https://github.com/Moulberry/AxiomPaperPlugin) by Moulberry, licensed under [MIT](crates/puffkin-axiom/LICENSE-AXIOM).
* **3D models of Bedrock skins (`puffkin-bedrock-skins`)**: In the file format of [Customizable Player Models](https://github.com/tom5454/CustomPlayerModels) by tom5454, licensed under [MIT](crates/puffkin-bedrock-skins/LICENSE-CPM).
* **Optimized redstone (`wire_network.rs` in `puffkin-blocks`)**: Based on [Alternate Current](https://github.com/SpaceWalkerRS/alternate-current) by Space Walker, licensed under [MIT](crates/puffkin-blocks/LICENSE-ALTERNATE-CURRENT).
* **Parity tests**: The idea to record scenarios on vanilla and compare every tick comes from [Hannes](https://github.com/hthoene) and [Soulshale](https://github.com/hthoene/soulshale), licensed under [Apache-2.0](https://github.com/hthoene/soulshale/blob/dev/LICENSE). We also use Soulshale's scenarios and its recorder, which are not part of this repository.
* **Libraries**: `./puffkin --licenses` shows the licenses of all libraries in our builds. [ci/licenses.py](ci/licenses.py) collects them.
* **Puff**: The owl belongs to ModLabsCC and is not under the GPL, and neither are the pictures of it: the [header](docs/header.svg) and the icons in `assets/`.
* **Third-Party Assets & Data**: Bedrock mappings, protocol conversion data, and Minecraft assets are subject to their respective licenses and attribution terms. See [assets/NOTICE.md](assets/NOTICE.md) for full details.
