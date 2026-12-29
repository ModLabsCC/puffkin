# Display scene

A data pack to compare displays between a Java and a Bedrock client. It has every kind of display turned in steps of 45°, stretched, mirrored, as a billboard, moving, riding, and with the settings that only some of them have.

1. Copy this folder into `datapacks/` of the world and run `/reload`.
2. Stand on open ground with both clients and run `/function display_scene:build`. The scene is south of you, about 20 blocks high and 16 wide to the west.
3. `/function display_scene:clear` removes it.

| Row, from the bottom | Shows, 6 to 18 blocks away: a block, a flat item, a block as an item, a text |
| :-- | :-- |
| 1 to 3 | Turned around X, Y and Z, each 45° further to the west |
| 4 | Another scale per axis, the same turned after it, before it, both, mirrored on X, on Y, on all axes, flat |
| 5 | The billboards `fixed`, `vertical`, `horizontal` and `center`, then a yaw, a pitch, both |

Above it are items in every `item_display` context, items with a special look, and stones with other light, glow, shadow and view range. Behind them are texts with lines, styles, letters, backgrounds and opacity. East of you is a stack of displays that ride each other, and one that turns, stretches and moves every three seconds.

[docs/bedrock-displays.md](../../docs/bedrock-displays.md) says what is known to look different.
