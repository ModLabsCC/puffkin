# Shared voice channels

[Plugins](../crates/puffkin-plugin-api/src/voice_chat.rs) can put players with the mod Simple Voice Chat into a channel, in which they hear each other at any distance. Such a channel can also reach over all servers of a network. A team or a party then keeps talking while its players are on different servers.

The servers send the voices to each other themselves. No proxy and no service has to be in between. Where they cannot reach each other, a small [relay](#the-interface-of-the-relay) can pass the packets on.

## Setup

In the `puffkin.toml` of every server of the network:

```toml
[networking.voice_chat.shared]
enabled = true
secret = "a long random text, the same on all servers"
address = "0.0.0.0:24455"
servers = ["lobby.internal:24455", "10.0.0.7:24455"]
```

- The secret needs at least 32 characters. `openssl rand -hex 32` makes a good one. Whoever knows it can listen to shared channels and speak in them.
- `address` is a UDP port of its own, which only the other servers have to reach. It is not the port for the voices of the players.
- `servers` are all others. Of two servers, it is enough that one names the other, so a new server that names the old ones works without a change to them. Names are looked up again every 30 seconds.
- The log says when a server is connected, when it is gone, and when it has another secret.

Without these settings, or while no other server is connected, a shared channel works like any other channel.

## What happens

- **A channel is the same** on two servers if the plugin and the channel have the same names there, and both servers share it. Each server adds its own players to it.
- **The server of the speaker** decides who may speak: `voicechat:speak` and plugins that mute somebody count as usual. **The server of the listener** decides in the same way who may listen.
- **A server only gets the voices** of channels in which somebody listens there.
- **Nothing waits.** A voice that gets lost or comes too late is not sent again. The servers repeat every 2 seconds who is in which channel. Once nothing has come from a server for 10 seconds, its players are no longer in the channels here.
- **Who changes the server** stays in the channel for the others for up to 10 seconds, until the next server has added them. They are never heard twice.
- **Everything is encrypted** with a key from the secret, and packets that somebody recorded do not count again.

A player can be in 100 shared channels at the same time. All others only reach this server.

## What players see

Nothing, unless the plugin shows the channel with `shown_as("Team Red")`. Then the mod shows it like one of its groups, with everyone in it on all servers:

- The heads at the edge of the screen and in the group screen, and who of them speaks.
- A slider for the volume of each of them, and "Muted". The mod remembers it on every server.
- The skin of somebody on another server is one of the default ones, because the client only knows the skins of players on its own server.

The mod can only show one group, so this is the order:

1. A group that the player has chosen or created in the mod. The player stays in the channel and still hears it. For everyone else in the channel, they still are in it.
2. The shown channel to which a plugin has added them last.

Players cannot leave a channel in the mod, and do not see it in the list of groups. The button to leave only opens this list, and the channel is still there afterwards. Give them a command if they should be able to leave.

## For plugins

```rust
use puffkin_plugin_api::VoiceChannel;

let red = VoiceChannel::new("team:red").shared().shown_as("Team Red");

context.listen::<PlayerJoinEvent>(async move |_, join| red.add(&join.player));
```

- **Add the player on every server,** mostly when they join. Channels do not go along with a player.
- **`get_all_members`** has everyone in the channel, also on other servers: UUID, name, whether they can speak and listen, and whether they speak right now. `get_members` are the players of this server.
- **Names of channels** are only compared and never sent, so two servers have to build them the same way, for example from the ID of a party.
- **`remove` and `close`** only count for the players of this server.

Native plugins have the same with `VoiceChat::join_channel` and `all_channel_members`.

## The interface of the relay

A relay helps where servers cannot reach each other, or where each one should only know one address. Every server names it in `servers`, and then no server has to name another one. It needs no secret. It can neither listen nor see names, only how many channels there are and how much is said in them.

Each packet is one UDP datagram of at most 2137 bytes. Numbers are big-endian:

| Bytes | What |
| :---- | :--- |
| 4 | `PVC` and the version of the format, `50 56 43 01` |
| 1 | The kind: 0 is a hello, 1 is about members, 2 is a voice |
| 8 | The number of the server. It is random and different after each start |
| 8 | A counter that only belongs to this server |
| 1 | How many channels follow, at most 100 |
| 8 each | The numbers of the channels |
| The rest | Encrypted |

The relay remembers the address from which each server sends, and what it wants to hear. Then it does this, always without changing the packet:

- **Hello (0):** its channels are the ones in which somebody listens on this server. Remember each of them for 10 seconds, and pass the packet on to all other servers. If there are more than 100, the server sends several hellos.
- **Members (1):** pass it on to all other servers.
- **Voice (2):** its channels are the ones in which the speaker can be heard. Pass it on to every other server that wants at least one of them, once to each.

Every server sends a hello at least every 2 seconds. Forget one after 10 seconds without any. Servers ignore their own packets and those that they have already got.

- Only servers should reach the relay. It cannot know who has the secret, and somebody without it could claim the number of another server.
- Do not keep voices that you cannot send right away. A late voice is worse than none.

<details>
<summary>The encrypted part, for other programs that want to take part</summary>

The key of a server is the HMAC-SHA256 of `packets` and its number, with the secret as the key. The encryption is AES-256-GCM. The nonce are four zero bytes and the counter, everything before the encrypted part is the additional data, and the tag of 16 bytes is at the end. A counter must never be used twice.

The number of a channel are the first 8 bytes of the HMAC-SHA256 of `channel`, the length of the plugin's name in bytes as 8 bytes, the name of the plugin, and the name of the channel.

| Kind | Content |
| :--- | :------ |
| Hello | The numbers of the servers it has heard from, 8 bytes each, at most 40. A server only takes members and voices from those that name it here |
| Members | For each player: the UUID, the length of the name as one byte, the name, a byte with flags, the number of channels as one byte, and for each channel its number and a byte with 1 for "speaks" and 2 for "listens". The flags are 1 for "turned voice chat off", 2 for "not connected with the mod", 4 for "speaks right now" and 8 for "has left the server" |
| Voice | The UUID of the speaker, a sequence number of 8 bytes, and the Opus frame of the mod. An empty frame says that the speaker has stopped |

Every list of members is complete for the players in it. Names have at most 64 bytes, and a packet about members at most 1200 bytes.

</details>

A small relay in Rust is part of [the tests](../crates/puffkin-core/src/net/voice_chat/tests_over_network.rs).
