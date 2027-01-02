# Seamless transfers

Java players can go from one Puffkin server to another over the connection they already have. They do not log in again, packs that both servers have stay loaded, and mostly there is not even a loading screen. `transfer` does this by itself wherever it is possible, and sends the normal transfer packet everywhere else.

Somebody has to lead the connection to the other server:

- **On one Linux machine,** the two servers do it themselves. Nothing has to be in front of them.
- **Behind Velocity or BungeeCord,** the proxy does it, [without any setup](#velocity-and-bungeecord).
- **On several machines,** without such a proxy, it needs a **relay**: something in front of the servers that passes on the bytes of the players and can lead a connection to another server. It never has to read those bytes. Hosts can [build it into what they already have](#the-interface-of-the-relay).

Where neither is possible, players go with the transfer packet.

## Setup

In the `puffkin.toml` of every server of the network:

```toml
[networking.java.seamless_transfer]
enabled = true
secret = "a long random text, the same on all servers"
```

- The secret needs at least 32 characters. `openssl rand -hex 32` makes a good one. Whoever knows it can send players to your servers without a login.
- The servers talk to each other at the same host and port that `transfer` gets. Those have to lead to the other server from there too.
- A server in online mode only takes players from servers that check them as well.

That is all if the servers run on the same Linux machine. The old server can stop or restart afterwards, and its players stay on the new one.

### Containers

Servers in containers on one machine need one of these:

- **The network of the machine,** such as `network_mode: host` in Docker Compose. Then they work like without containers.
- **A folder that both can reach.** Add the same volume to both and name it in the settings:

  ```toml
  [networking.java.seamless_transfer]
  socket_folder = "/transfers"
  ```

  The connection of a player still goes through the container in which they joined first. If that one stops, they are disconnected.

### With a relay

```toml
[networking.proxy]
enabled = true

[networking.proxy.haproxy]
enabled = true
```

Only the relay may reach the Java ports. Puffkin believes the PROXY header of everybody who connects. If the servers cannot reach each other at the host and port of a transfer, they can do it [through the relay](#servers-that-cannot-reach-each-other).

### Velocity and BungeeCord

There is nothing to set up. `transfer` asks the proxy which of its servers has the host and port, and lets it send the player there. So use the address from the settings of the proxy, or another name for the same IP address.

- Players see the screens of the configuration phase for a moment, and packs that both servers have stay loaded. This works for every Java version, and clients before 1.20.2 only load a new world.
- If the proxy does not know the address, the player goes with the transfer packet.
- If it cannot reach the server or the server refuses the player, they stay, and the proxy tells them why.
- In Velocity, `bungee-plugin-message-channel` has to stay on. Without it, every transfer takes 3 seconds longer and goes with the transfer packet.

The rest of this page is about servers without such a proxy, except for what it says about [plugins](#for-plugins).

## What happens

1. The old server asks the new one, over an encrypted connection, whether the player may come. Bans, the whitelist, the player limit and `AsyncPlayerPreLoginEvent` count like on every login. The new server also starts to load the chunks around the player. They keep playing until the answer.
2. If the new server refuses or takes longer than 5 seconds, the player stays and sees why.
3. Otherwise the player leaves the old server, which saves them.
4. The connection goes to the new server, and the player joins there in the first of the [ways below](#what-players-see) that is possible. A plugin that refuses them in `PlayerLoginEvent` disconnects them, because they have left the old server.
5. If the connection does not get there, it comes back, and the player joins the old server again.

Bedrock players still go with the transfer packet, and so do players behind Vine and everybody whose target does not answer like a Puffkin server with the same secret. Java clients only know that packet since 1.20.5. The seamless way works from 1.20.2 on.

## What players see

| Way | What the player sees | Needs |
| :-- | :------------------- | :---- |
| The world stays | The new world appears around them, like after a teleport | The same world name, dimension type, sea level, `hardcore` and `online_mode`, and both worlds flat or both not |
| New world | A loading screen for a moment | The same packs, datapack registries and Minecraft version on both servers |
| Configuration phase | The loading screens of a login. Packs that both servers have stay loaded | A client since 1.20.2 |
| Transfer packet | A new connection, with all screens | A client since 1.20.5 |

Each way also needs everything below it in the table. The first three also need that both servers are on one Linux machine or behind a relay. Tags of datapacks may differ in all of them. Players with an older Minecraft version go the same ways as those with the newest one.

A player also gets a new world or goes to the configuration phase

- if they are dead or still see a loading screen when they leave,
- if a plugin of one of the servers translates their Minecraft version,
- after a plugin sent them [raw packets](#raw-packets) of which the server does not know what they leave on the client,
- if something on the new server already has their entity ID. The servers start with random IDs, so this is rare.

If the world stays, the biome colors at the borders between biomes can differ slightly, because clients only get the seed for them with a new world.

## For plugins

Plugins send players with `transfer` as before and need no change. With the plugin API, they can also cover the moment in between, for example with a fade to black:

```rust
use puffkin_plugin_api::{Transfer, scheduler, transfer};

// The new server is ready. The player leaves once this is over
transfer::on_departure(async |departure| {
    fade_to_black(&departure.player);
    scheduler::wait(Duration::from_millis(500)).await;
});

// On the new server: the player sees the world and the chunks around them
transfer::on_arrival(async |player, arrival| fade_back(&player));

let way = player.transfer_with(Transfer::new("game.example.com", 25565).data("arena")).await;
```

- **Before the player goes,** a handler of `on_departure` can hold them for up to 10 seconds, or keep them here. They play on meanwhile. It knows which of the ways above it will be.
- **After they have arrived,** `on_arrival` runs once the chunks around them are there. It also runs for a player who had to come back.
- **Data goes along:** up to 64 KiB for the plugins of the new server, such as where the player should appear. `get_arrival` has it from the first event of the player on. Only servers with the secret can send it.
- **The result** of `transfer_with` is the way the player went, or why they are still here, with the reason the new server gave.
- **Cookies** go along on every way, also with a new connection or behind a proxy. `store_cookie` of a Java player keeps up to 5 KiB in their game, and `get_cookie` reads it on the next server, already when they log in. Players can change their cookies, so sign what has to be true.
- **Behind Velocity or BungeeCord,** no data goes along, and `on_arrival` does not run on the new server. It runs on the old one for a player who stays because the proxy could not switch.
- **The old way** stays possible with `by_new_connection`. If the new server has to start first, something has to take the connection and answer within 30 seconds, or the game gives up.

A title with one large black character from a resource pack fills the screen. Titles and sounds go on while the player changes the server, as long as [the world stays](#what-players-see). [A complete plugin](../crates/puffkin-plugin-api/tests/fixture/transfer.rs) is part of the tests.

Native plugins have `PlayerTransferReadyEvent`, `PlayerTransferArriveEvent` and `Player::transfer_with`.

### Raw packets

Most raw packets that plugins use to draw something do not cost the player their world:

- **Nothing stays** of titles, action bars, chat messages of the server, sounds, particles, and changes of blocks and biomes.
- **The next server sends its own** time, weather, advancements, and texts around the player list. Dialogs close.
- **The old server removes** boss bars, waypoints with a UUID, and entries in the player list. A plugin on the next server shows them again when the player joins.

After any other raw packet, such as one with an entity or one that removes the player's own entry, the player always goes through the configuration phase.

## The interface of the relay

**1. Say where you take requests.** The relay starts each connection to a server with a PROXY header of version 2. In it, the value of type `0xE9` is an HTTP address for requests about this connection, such as `http://10.0.0.1:8080/connections/6f1c…`. It should have something in it that nobody can guess, and only the servers should reach it.

**2. Take the request.** When a player goes, the server sends a `POST` with this body:

```json
{ "host": "game.example.com", "port": 25565, "start": "EwCI…" }
```

`host` and `port` are what the plugin or command asked for. `start` is Base64. Answer within 3 seconds: any status from 200 to 299 if you do it, and any other one if you do not know the target. The player then gets the transfer packet.

**3. Let go of the old server.** After the answer:

- Stop reading from the player. Every byte you have read already still has to go to the old server.
- Close your sending side of the connection to the old server. Pass on to the player what still comes from there, until it closes its side too.

**4. Connect to the new server.** Send your PROXY header with an address for this connection, then `start`. Wait for the first byte of the server. After that, pass on the bytes in both directions as usual.

**5. Go back if that fails.** If you cannot connect, or the new server closes the connection before its first byte, do step 4 with the old server and the same `start`.

No byte of the player may get lost or be sent twice, because the connection is encrypted and both sides count along. The servers wait for each other for 10 seconds.

### Servers that cannot reach each other

Servers in containers or on different machines often have no way to each other. Tell them where the relay takes such connections, and they no longer connect to the target themselves:

```toml
[networking.java.seamless_transfer]
through = "10.0.0.1:25566"
```

The old server connects there for its question in step 1 of [what happens](#what-happens). Its first packet is a normal handshake of Minecraft with the port that `transfer` got. The host in it consists of three parts with a zero byte between them:

| Part | Example |
| :--- | :------ |
| The host that `transfer` got | `game.example.com` |
| `puffkin-transfer-` and a number, which is the same on servers that understand each other | `puffkin-transfer-5` |
| The UUID of the player | `069a79f4-44e9-4726-a5be-fca90e38aaf5` |

Read the packet, decide whether this server may send this player there, and connect to the target. Send it a PROXY header of version 2 with the command `LOCAL`, because this connection is not from a player, then the packet as it was. After that, pass on the bytes in both directions until both sides have closed. To refuse, close the connection. The player then gets the transfer packet.

- You can start the target first. The old server waits up to 25 seconds until both can talk, and the player keeps playing.
- The target refuses a question about any other player than the one in the first packet.

A small relay in Rust is part of [the tests](../tools/puffkin-headless-client-bot/src/bot_tests/seamless_transfer.rs).
