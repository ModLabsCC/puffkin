# Looking through the eyes of others on Bedrock

On Java, a player looks through the eyes of an entity after one packet: `/spectate`, a click on an entity as a spectator, or `set-camera` of a plugin. The client follows the entity by itself. Bedrock Edition has nothing like it, but a camera that the server puts anywhere. Puffkin uses it for the same calls, so a plugin does not need to know who plays on what.

**It has not been seen on a real Bedrock client yet.** The packets are written after Mojang's documentation of protocol 2259, and the tests check their bytes and when they are sent.

| When | What Bedrock players get |
| :-- | :-- |
| They join | `CameraPresets` with one camera, `minecraft:free` |
| The entity moves or turns | `CameraInstruction` with the place of its eyes and a linear ease of 0.1 seconds, once a tick |
| It moves 8 blocks or more in a tick, or it is a display without a teleport duration | The same without an ease, so the camera jumps |
| The camera is 8 blocks further than the last time | A teleport of the player, because the client only keeps what is around them |
| It is over | `CameraInstruction` with `Clear`, and a teleport to where the player is now |

While it lasts, the server ignores where the client says its player is. Sneaking ends it, as on Java.

## Differences to Java

- Java shows a spectator what a creeper, a spider or an enderman sees with a filter. Bedrock players get none.
- The entity itself is not hidden. That only matters for those with a body around their eyes, such as another player.
- Bedrock players see a camera a tick later.
