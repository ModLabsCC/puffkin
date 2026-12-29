# New content from plugins and data packs

Status: state of 2026-12-29. Data packs in plugins, enchantments, items, biomes and dimension types are built. Blocks and mobs are not.

## Intent

A plugin can change as much of the game as a mod, and players join with an unmodified client. What the game already reads from data packs stays in that format. A plugin brings its data pack in the plugin file with `data_pack!`.

## State

| Content | State |
| :-- | :-- |
| Data packs in plugins | Done. Recipes, loot tables, advancements, damage types, functions, tags |
| Enchantments | Done. With their effects, in enchanting tables, anvils and commands |
| Items | Done, see below |
| Biomes | Done, see below. At most 256 in total |
| Dimensions | Done, see below. Each with its own height, light and rules |
| Blocks | Not started. The list is fixed at build time |
| Mobs | Not started. Plugins can give the existing ones another AI, attributes and looks |

## Items

`data/<namespace>/item/<name>.json` has a `base`, an item of the game, and `components` that differ from it. Vanilla has no such folder.

- `puffkin_data::custom_item` keeps them. They are `&'static Item`s with ids after the built-in ones and stay until the server stops. `Item::base()` is the vanilla item, `works_like()` asks for its behaviour and `full_name()` is the name with its namespace. `registry_key` has no namespace for vanilla items.
- `datapack/item_loader.rs` reads them before everything else in the packs, because recipes, tags, loot tables and enchantments name them.
- Java clients never see their ids or names. They get the base with the components that differ, and the name in the custom data under `puffkin:custom_item`, which creative clients send back. That happens where data leaves the server: item stacks, block entities, tooltips, dialogs, and entries of registries. **Anything new that sends an item or its name has to do the same**, or clients disconnect.
- A PNG next to the JSON, `<name>.png`, is the picture for Bedrock players. They learn the item when they join, by its own name, with the pack that the server builds for them (`net/bedrock/custom_items.rs`). Whoever joined before the item was added sees the base. [More about Bedrock](../../bedrock-displays.md#custom-items).
- An item that nothing defines is kept as `puffkin:missing_item` with its data. Once its pack is back, it returns the next time it is loaded, for players when they join.
- Components that only name items, `repairable` and `lock`, name the bases for clients. The original is in the custom data under `puffkin:components`, so a creative client does not lose it.

They do not take over what the game knows by name about the base: recipes, tags, villager trades, composting, brewing and the food of animals. Conditions of loot tables do accept the base, so custom shears cut leaves.

## Follow-ups for items

In the order of their use for players:

1. Try them with a real Bedrock client: pictures, name, lore and glint, the creative inventory, and joining with and without their pack. The Java client of 26.4.1 went through pictures from a resource pack, creative inventory, recipe book, anvil, stonecutter, smithing table and a pack that was gone for a while.
2. Pictures on Bedrock for items that work like a block, a bow, armor and others that its client knows by name.
3. Composting, brewing and animal food as fields or tags, once somebody needs them.
4. The statistics screen leaves them out, because the client has no place for them. The server counts them.

What the Java client does on its own and the server cannot change:

- It checks items in commands itself, so the names of custom items are red in the chat line and nothing is suggested for the argument after them. The command works.
- It sorts recipes by the base. The recipe book marks recipes of the base as possible, and the stonecutter lists them. The server refuses those.

## Dimensions

A pack adds a world with `dimension/<name>.json`, and `dimension_type/<name>.json` sets its height, light and rules. A plugin opens more worlds with one of these types through `create_world_with_dimension_type`.

- `datapack/dimension_type.rs` reads the types and `datapack/dimensions.rs` the worlds. `Dimension::minecraft_name` says which world it is, `type_name` which type it has. Ask the fields for rules, and compare the name only where vanilla compares the dimension.
- Types are not loaded again while the server runs, as in vanilla. Players keep the ids they got when they joined.
- **Worlds that exist already keep their height.** The first start with a world writes it to `data/minecraft/puffkin_dimension_height.dat` in the folder of the dimension. If the type has another height later, the world keeps the old one and the log says so. Without this file, as in older worlds, the saved chunks tell the height.
- Older Java clients get the type as their version writes it, and chunks cut to what it can show. Bedrock clients only know three heights, so they see the part of a world that fits.

## Biomes

`worldgen/biome/<name>.json` as in vanilla: climate, colours, mob spawns, carvers, features, music and sounds. `worldgen/feature`, `worldgen/placed_feature`, `worldgen/block_state_provider` and `worldgen/carver` add what it names or change vanilla's.

- `datapack/biome_loader.rs` reads the biomes, and `puffkin_world::generation::feature::reader` the features. The build turns the same files of vanilla into code, and tests compare the two.
- `puffkin_data::custom_biome` and `added_feature` keep them. They stay in memory until the server stops, because chunks and plugins point to them.
- A file that a client could not read is left out with a line in the log, since clients leave over it. Music and sounds of a resource pack have to be written as `{"sound_id": "my_plugin:music"}`.
- `register_custom_biome` still only takes colours and climate. Everything else needs a data pack.
- **256 biomes in total are enough for now.** Vanilla has 68, which leaves 188. An id takes one byte in every palette and in the code that looks up biomes for each block, and two would cost memory in all worlds. Chunks on disk have names, so a wider id would not change saved worlds.

Missing, each with a line in the log: tags of placed features, mob counts other than a number or `uniform`, and carvers with a height of `biased_to_bottom` or `weighted_list`. A pack can change a carver of vanilla only for the biomes that it brings itself. A `multi_noise` source of a pack with a `biomes` list of its own, and `checkerboard`, do not work either.

## Next steps

1. **Try dimensions and biomes with real clients**, Java and Bedrock: heights, light, sky, music and sounds. So far only tests, a bot and the original game's own packet code have seen them.
2. **Blocks and mobs.** The largest step. An unmodified client cannot learn either, so they need a stand-in as items have: a vanilla state or a display entity, and for mobs a vanilla mob with another model. Decide first whether that is enough, or whether it needs the [Fabric support](2026-12-23-fabric-mod-support-design.md).

## Found on the way

- `puffkin:redstone_parity_t_flip_flop_dropper_hopper` failed in the GameTests, on `main` from before the items too: with `--verify` in 251 of 400 runs, at tick 16. CI runs each GameTest only once and without rotation, where it passed, so nobody noticed. The server was right: dust updated both droppers, and vanilla's order of the two depends on the position. The test now powers them apart from each other.
- `puffkin:crafter_crafts_into_chest` only passed without rotation, because the test did not turn its crafter. The helpers can do that with `rotated`. Many older tests have the same mistake.
