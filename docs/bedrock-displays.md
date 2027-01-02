# Displays and custom items on Bedrock

Bedrock Edition has no display entities. This page says what Puffkin sends instead, which signs and orders it assumes, and what Bedrock players see in another way than Java players.

**None of it has been seen on a real Bedrock client yet.** The tests compare Puffkin's own model of the client with vanilla's Java code. "Not checked" below marks the parts of that model which only a client can confirm. The [display scene](../tools/display-scene/README.md) shows all of them at once.

## What a Bedrock player gets

| On Java | On Bedrock |
| :-- | :-- |
| Block and item displays | An actor of our own, `puffkin:display`, that holds the block or item in its hand. Its 30 properties have the transformation, and Molang in the pack moves the bones, so smooth turns need no packets |
| Text displays | A text shape of the packet `PrimitiveShapes`, on a hidden armor stand. The client cannot fade between two shapes, so every tick of a change is sent |
| Custom items with a picture | An item of their own that the client learns about when it joins |
| Added blocks with a picture | [A real block](superpowers/specs/2026-12-29-plugin-content.md#how-bedrock-players-see-it) that the client learns about when it joins, so they need no display |
| Added mobs with a model | [An actor of their own](superpowers/specs/2026-12-29-plugin-content.md#how-bedrock-players-see-it-1) that the client learns about when it joins |

The actor, the pictures and the models of mobs are in a small resource pack that the server builds itself and offers to every Bedrock player. The player can join without it, and the client does not tell the server. They then see no block and item displays, no pictures of custom items and blocks, and no added mobs that have a model.

Issue #90 asked to choose between models in a pack and a vanilla entity that holds the block. This is a mix: the hand shows the block that the client already has, so no block needs a model, and bones of our own turn and stretch it on each axis, which a vanilla entity cannot.

## Order and signs

Java puts a display together from right to left: right rotation, scale, left rotation, translation, billboard or the rotation of the entity.

| What | Assumed | From |
| :-- | :-- | :-- |
| Order of the bones | As on Java, one bone each | How bones nest in Bedrock's models |
| World rotation `Rz(a) · Ry(b) · Rx(c)` | Angles `(c, -b, -a)` of a bone, in degrees | Not checked |
| World translation `(x, y, z)` | Position `16 · (x, y, -z)` of a bone | Not checked |
| Model to world | `diag(1, -1, -1)` | Not checked |
| Billboards, pitch | `-query.camera_rotation(0)` | Mojang's `animation.actor.billboard`, not checked |
| Billboards, yaw | `query.camera_rotation(1) - 180` | Mojang's `animation.actor.billboard`, not checked |
| Pose of a block, a flat item and a tool in the hand | `held_pose` in `display/actor.rs`, like Java before 1.8 | Not checked |
| Place and size of a text | `text_shape.rs`, with the measurements of Geyser | Geyser's `TextDisplayEntity` |

To check them: turn one display by 45° around one axis at a time and compare it with Java. A wrong sign turns it the other way, a wrong order only shows with two turns or with a turn and different scales.

The tests hold the corners of every block, item and text to 0.001 blocks of vanilla's result: 10,000 random transformations, all pairs of 45° steps, a pitch of 90° up and down, mirrored and flat ones, quaternions of another length, and every tick of a turn.

## Block displays that look like another state

200 of 37,840 states (0.53 %) have no state of their own on Bedrock and look like a similar one. The aim is 37. `only_these_states_look_like_another_one` counts them.

| Block | States | Why |
| :-- | --: | :-- |
| Chests | 160 | Bedrock keeps the two halves of a double chest in block entity data, which an item in the hand has not. Both halves look like a single chest |
| Pistons, sticky pistons | 12 | The arm is block entity data too. An extended one looks retracted |
| Piston heads | 12 | The short ones only exist while a piston moves |
| Vines | 16 | Bedrock has no vines on the side of the block above |

They need models in the pack. That makes sense once the pack has been tried with a client. In a placed world, extended pistons and double chests are right. Buttons on floors and ceilings that face east or west, and vines on the side of the block above, are not: these states don't exist on Bedrock. Displays turn the buttons.

Air, barriers, light, structure voids, bubble columns, moving pistons, water and lava show nothing, as on Java.

## Other differences

Blocks and items:

- Doors, torches, flowers, rails, redstone and other blocks that a Bedrock player holds as a flat picture are probably flat here too.
- Chests, signs, banners, beds, skulls and other blocks with a block entity show what the client draws in the hand.
- Not checked: whether a held block shows its state at all, or always the default one.
- Tridents, shields, bows, crossbows, spyglasses, heads and banners have a pose of their own in Bedrock's hand, which the pack does not undo.
- Spears are a bit too thick, because the pose of an item has one scale for all axes.
- `brightness`, `shadow_radius`, `shadow_strength` and the outline of glowing displays do nothing.
- `view_range` counts, but the client also hides actors beyond its own distance for them.
- A display that is still turning in its `teleport_duration` keeps the pace of that turn when it moves again. On Java the turn starts over.

Texts:

- One scale for both axes. A text that Java stretches keeps its height.
- `vertical` turns to the camera on both axes, like `center`. `horizontal` does not turn to it at all, like `fixed`, but keeps the pitch at 0.
- Several lines are always centred.
- No shadow, no underlined and no crossed out letters, and `brightness` does nothing.
- The letters are those of Bedrock, so lines are a bit wider or narrower. They break at the same words.

Displays that ride something: Bedrock would put them where its own riders sit, so the server moves them itself.

## Custom items

A picture `data/<namespace>/item/<name>.png` next to the `.json` of a [custom item](superpowers/specs/2026-12-29-plugin-content.md#items) is what Bedrock players see. Java players still need a resource pack with the component `item_model`.

- Clients only learn new items when they join. Whoever is online during a `/reload` sees the base of an item that it adds until they join again.
- Items that work like a block, a bow, a crossbow, a trident, a brush, a spyglass, a fishing rod, a bucket, a glass bottle, a written book, a spear, a map, a horn, a bundle, or anything that can be worn, keep the look of their base. The client only handles these for the items of the game.
- Items in campfires, jukeboxes and other blocks look like their base.
- Items without a picture that place an added block show that block.
- Not checked: all of it, above all the speed of tools, eating, cooldowns and the picture in the hand.

## Items from PackForge

A Java pack can give an item another look, for example for a value in `custom_model_data`. For Bedrock, [PackForge](https://packforge.cc) turns each of these looks into an item of its own and writes a file that says when to show it, in the format of Geyser's item mappings. Puffkin reads that file from `<packforge_url>/serve/<name>.mappings.zip` and does what Geyser and PackForgeCompanion do.

- Bedrock players see the looks that the pack had when they joined.
- `match` on `custom_model_data`, `range_dispatch` on `custom_model_data`, `damage` and `count`, and `condition` on `custom_model_data`, `damaged` and `broken` work. A look that asks for something else is left out, and the log says how many.
- Items that work like a bow or can be worn keep the look of their base, like [custom items](#custom-items).
- Displays show the base of the item. The models from PackForge hang on the hand in a pose of their own, and where that puts them has to be measured on a client first.
- Mappings for blocks and for the locator bar are not read.
- Not checked: all of it. The tests use files like those from PackForge, no client has joined with one.
