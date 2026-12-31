# Seamless transfers

Java players can go from one Puffkin server to another over the connection they already have. They do not log in again, packs that both servers have stay loaded, and mostly there is not even a loading screen. `transfer` does this by itself wherever it is possible, and sends the normal transfer packet everywhere else.

It needs a **relay**: something in front of the servers that passes on the bytes of the players and can lead a connection to another server. It never has to read those bytes. Without a relay, players go with the transfer packet.

## Setup

In the `puffkin.toml` of every server of the network:

```toml
[networking.proxy]
enabled = true

[networking.proxy.haproxy]
enabled = true

[networking.java.seamless_transfer]
enabled = true
secret = "a long random text, the same on all servers"
```

- The secret needs at least 32 characters. `openssl rand -hex 32` makes a good one. Whoever knows it can send players to your servers without a login.
- Only the relay may reach the Java ports. Puffkin believes the PROXY header of everybody who connects.
- The servers talk to each other at the same host and port that `transfer` gets. Those have to lead to the other server from there too.
- A server in online mode only takes players from servers that check them as well.

## What happens

1. The old server asks the new one, over an encrypted connection, whether the player may come. Bans, the whitelist, the player limit and `AsyncPlayerPreLoginEvent` count like on every login. The new server also starts to load the chunks around the player. They keep playing until the answer.
2. If the new server refuses or takes longer than 5 seconds, the player stays and sees why.
3. Otherwise the player leaves the old server, which saves them.
4. The relay leads the connection to the new server, and the player joins there in the first of the [ways below](#what-players-see) that is possible. A plugin that refuses them in `PlayerLoginEvent` disconnects them, because they have left the old server.
5. If the connection does not get there, it comes back, and the player joins the old server again.

Bedrock players still go with the transfer packet, and so does everybody whose target does not answer like a Puffkin server with the same secret. Java clients only know that packet since 1.20.5. The seamless way works from 1.20.2 on.

## What players see

| Way | What the player sees | Needs |
| :-- | :------------------- | :---- |
| The world stays | The new world appears around them, like after a teleport | The same world name, dimension type, sea level, `hardcore` and `online_mode`, and both worlds flat or both not |
| New world | A loading screen for a moment | The same packs, datapack registries and Minecraft version, and a client of that version |
| Configuration phase | The loading screens of a login. Packs that both servers have stay loaded | A client since 1.20.2 |
| Transfer packet | A new connection, with all screens | A client since 1.20.5 |

Each way also needs everything below it in the table, and the first three need the relay. Tags of datapacks may differ in all of them. A player also gets a new world or goes to the configuration phase

- if they are dead or still see a loading screen when they leave,
- after a plugin sent them packets of its own, because the server does not know what their client shows then,
- if something on the new server already has their entity ID. The servers start with random IDs, so this is rare.

If the world stays, the biome colors at the borders between biomes can differ slightly, because clients only get the seed for them with a new world.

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

A small relay in Rust is part of [the tests](../tools/puffkin-headless-client-bot/src/bot_tests/seamless_transfer.rs).
