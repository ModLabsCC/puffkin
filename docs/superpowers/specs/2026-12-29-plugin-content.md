# New content from plugins and data packs

Status: state of 2026-12-29. Data packs in plugins, enchantments and items are built. Dimension types, fuller biomes, blocks and mobs are not.

## Intent

A plugin can change as much of the game as a mod, and players join with an unmodified client. What the game already reads from data packs stays in that format. A plugin brings its data pack in the plugin file with `data_pack!`.

## State

| Content | State |
| :-- | :-- |
| Data packs in plugins | Done. Recipes, loot tables, advancements, damage types, functions, tags |
| Enchantments | Done. With their effects, in enchanting tables, anvils and commands |
| Items | Done, see below |
| Biomes | Partly. Colours, temperature and rain. Mob spawns, features, music and sounds are missing. At most 256 in total |
| Dimensions | Partly. Any number of worlds, but only as overworld, nether or end. A `dimension_type` of a pack changes some rules of these three, not the height |
| Blocks | Not started. The list is fixed at build time |
| Mobs | Not started. Plugins can give the existing ones another AI, attributes and looks |

## Items

`data/<namespace>/item/<name>.json` has a `base`, an item of the game, and `components` that differ from it. Vanilla has no such folder.

- `puffkin_data::custom_item` keeps them. They are `&'static Item`s with ids after the built-in ones and stay until the server stops. `Item::base()` is the vanilla item, `works_like()` asks for its behaviour and `full_name()` is the name with its namespace. `registry_key` has no namespace for vanilla items.
- `datapack/item_loader.rs` reads them before everything else in the packs, because recipes, tags, loot tables and enchantments name them.
- Java clients never see their ids or names. They get the base with the components that differ, and the name in the custom data under `puffkin:custom_item`, which creative clients send back. That happens where data leaves the server: item stacks, block entities, tooltips, dialogs, and entries of registries. **Anything new that sends an item or its name has to do the same**, or clients disconnect.
- A PNG next to the JSON, `<name>.png`, is the picture for Bedrock players. They learn the item when they join, by its own name, with the pack that the server builds for them (`net/bedrock/custom_items.rs`). Whoever joined before the item was added sees the base. [More about Bedrock](../../bedrock-displays.md#custom-items).
- An item that nothing defines is kept as `puffkin:missing_item` with its data, and comes back with its pack.

They do not take over what the game knows by name about the base: recipes, tags, villager trades, composting, brewing and the food of animals. Conditions of loot tables do accept the base, so custom shears cut leaves.

## Follow-ups for items

In the order of their use for players:

1. Try them with real clients, Java and Bedrock: pictures from a resource pack, creative inventory, recipe book, anvil and stonecutter. So far only bots and the original game's own packet code have seen them.
2. Suggest their names in `/give` and the other commands. Clients only suggest what they know, so the server has to answer.
3. Pictures on Bedrock for items that work like a block, a bow, armor and others that its client knows by name.
4. A click on an added smelting recipe in the recipe book does not fill the furnace. Crafting recipes do.
5. Composting, brewing and animal food as fields or tags, once somebody needs them.
6. The statistics screen leaves them out, because the client has no place for them. The server counts them.

## Next steps

1. **Dimension types and fuller biomes.** Heights, light and rules of a `dimension_type` for worlds of their own, and mob spawns, features, music and sounds for biomes. Clients accept both, because these registries are sent when they join.
2. **Blocks and mobs.** The largest step. An unmodified client cannot learn either, so they need a stand-in as items have: a vanilla state or a display entity, and for mobs a vanilla mob with another model. Decide first whether that is enough, or whether it needs the [Fabric support](2026-12-23-fabric-mod-support-design.md).

## Found on the way

- `puffkin:redstone_parity_t_flip_flop_dropper_hopper` fails in the GameTests, on `main` from before the items too: with `--verify` in 251 of 400 runs, at tick 16. CI does not run GameTests, so nobody noticed.
- The GameTest helpers do not turn the direction of crafters, so `puffkin:crafter_crafts_into_chest` only passes without rotation.
