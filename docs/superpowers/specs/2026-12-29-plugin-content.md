# New content from plugins and data packs

Status: state of 2027-01-02. Data packs in plugins, enchantments, items, blocks, mobs, biomes, dimension types and a Fabric mod for blocks are built.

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
| Blocks | Done, see below. Displays on Java, or real blocks with our Fabric mod. Real blocks on Bedrock. Nobody has seen them on a real Bedrock client yet |
| Mobs | Done, see below. Displays on Java, an actor of their own on Bedrock. Nobody has seen them on a real Bedrock client yet |

## Items

`data/<namespace>/item/<name>.json` has a `base`, an item of the game, and `components` that differ from it. Vanilla has no such folder.

- `puffkin_data::custom_item` keeps them. They are `&'static Item`s with ids after the built-in ones and stay until the server stops. `Item::base()` is the vanilla item, `works_like()` asks for its behaviour and `full_name()` is the name with its namespace. `registry_key` has no namespace for vanilla items.
- `datapack/item_loader.rs` reads them before everything else in the packs, because recipes, tags, loot tables and enchantments name them.
- Java clients never see their ids or names. They get the base with the components that differ, and the name in the custom data under `puffkin:custom_item`, which creative clients send back. That happens where data leaves the server: item stacks, block entities, tooltips, dialogs, and entries of registries. **Anything new that sends an item or its name has to do the same**, or clients disconnect.
- The name is there a second time under `$jade:stack`, where the client mod Jade looks for it. Jade then shows the namespace of the item instead of "Minecraft". A resource pack gives it a proper name with `"jade.modName.<namespace>": "My Pack"` in a language file. A stack that has its own `$jade:stack` keeps it.
- A PNG next to the JSON, `<name>.png`, is the picture for Bedrock players. They learn the item when they join, by its own name, with the pack that the server builds for them (`net/bedrock/custom_items.rs`). Whoever joined before the item was added sees the base. [More about Bedrock](../../bedrock-displays.md#custom-items).
- An item that nothing defines is kept as `puffkin:missing_item` with its data. Once its pack is back, it returns the next time it is loaded, for players when they join.
- Components that only name items, `repairable` and `lock`, name the bases for clients. The original is in the custom data under `puffkin:components`, so a creative client does not lose it.

They do not take over what the game knows by name about the base: recipes, tags, villager trades, composting, brewing and the food of animals. Conditions of loot tables do accept the base, so custom shears cut leaves.

## Blocks

`data/<namespace>/block/<name>.json` has a `base`, a block of the game. The new block works like it: shape, states, redstone, tools, tags, and what happens when somebody uses it. Everything else is optional.

```json
{
  "base": "iron_ore",
  "hardness": 4.5,
  "blast_resistance": 6,
  "light": 9,
  "requires_tool": true,
  "sound": "amethyst_block",
  "map_color": "color_red"
}
```

`hardness` -1 is for a block that only creative players break. `light` goes from 0 to 15.

### Its item

- Each block comes with an item of its name. `gem/ruby_ore` is "Ruby Ore" and looks for the model `assets/<namespace>/items/gem/ruby_ore.json` in the resource pack. Language files name it with `block.<namespace>.gem.ruby_ore`.
- An `item/<name>.json` with the same name replaces that item. Its base should not be a block: clients would place that one by themselves, before the server places the right one.
- Without a loot table in `loot_table/blocks/<name>.json`, it drops what its base does, and itself where the base drops itself.

### How Java players see it

Players need no mod. The client gets a block that it knows, and the server shows the item of the block in an item display at the same place.

- The model is the one of the item. It faces north and stands upright, and the server turns it for `facing` and `axis`. All other properties are in the component `block_state` of the item, so an item model can choose with `minecraft:select` and the property `minecraft:block_state`. A lamp that is on, a slab and the arms of a fence work that way.
- A full block is a barrier for the client, and a block without collision is a structure void. Every other shape needs a block with the same one, because clients move their player by themselves. There the client has the base, and the display covers it. A model that is smaller than the base shows what is behind it.
- Only blocks that somebody could see have a display. A client draws a display slower than a block, so these are for decoration, ores and machines. Nobody should build a whole city with them.
- `"java": {"block": "note_block[instrument=bell,note=3]", "display": false}` takes a real block of the client instead, whose look a resource pack changes. That is as fast as any block. But the pack has to find a state that nobody needs, and the client treats the block like a note block. With `display` left out, the display covers the block.

What a client cannot do:

- There are no cracks while somebody mines a block that is a barrier for the client.
- Blocks that move on a piston or fall look like their base, or vanish until they stop.
- Steps and parts away from the middle of a block can flicker from afar, because the base is right behind them.
- What a block entity draws is missing, such as the text of signs and the cloth of banners.

Older games:

| Java version | What players see |
| :-- | :-- |
| 1.21.4 and newer | The same as in the newest game |
| 1.21.2 and 1.21.3 | The same, but they look for the model in `models/item`, and properties don't change it |
| 1.19.4 to 1.21.1 | The base. With `custom_model_data` in the item, what the resource pack has for it |
| Before 1.19.4 | No displays, so nothing where the client has a barrier. Name a visible block in `java.block` if such players can join |

With our Fabric mod:

[Puffkin Blocks](../../../client-mod/README.md) makes them real blocks for the players who have it. It is an extra for a better feel and more frames, and nobody has to have it. All of the above is for players without it.

- The client learns the blocks when it joins, and puts them where others have a display. So they have cracks, and can stand as close together as any other block. Blocks with `"display": false` are real as well.
- They look like the item model. A resource pack can have a file in `blockstates` for them instead.
- The client mines them by itself, with the hardness and tool of the block. Rules of plugins still count.
- Blocks that move on a piston or fall, and what a block entity draws, are as without the mod.
- Everything that sends blocks to Java clients still sends `BlockStateId::for_java`, because all of them get the same packets. `net/java/block_mod.rs` tells the mod the rest.

### How Bedrock players see it

Their clients learn of blocks when they join, so they get a real one that they place, mine and walk on like those of the game. It only needs a picture, because the resource pack of Java is not for them. A PNG next to the JSON, `<name>.png`, is the one for all sides. For more than that:

```json
{
  "base": "furnace",
  "bedrock": {
    "textures": {"all": "oven_side", "north": "oven_front", "up": "oven_top"},
    "variants": {
      "lit=true": {"north": "oven_front_on"}
    }
  }
}
```

- The names are paths of PNG files in the `block` folder of the same namespace, without `.png`. A name of a side counts more than `side`, which are the four around it, and that more than `all`.
- The front of the block is `north`, as in the item model for Java. The server turns it for `facing` and `axis`.
- `variants` has the pictures that are different in some states, such as `lit=true` or `facing=north,lit=true`. Where several fit, the one with more properties wins.
- The shape is the outline of the base with the part of the picture at each place, or two crossed pictures for plants. Only blocks based on ice, tinted or stained glass can be half transparent. In all others a pixel is there or it isn't.
- The item in the hand is the block, unless `item/<name>.json` has a picture of its own.
- A block without a picture looks like its base, and so do all blocks for players who joined before a reload added them.
- These always look like their base, because clients need the real one: what players climb, bounce on, sink into or are slowed down by, signs, lecterns, beacons and pistons. The log says so if one has pictures.

The client counts as few states as possible. Those that look and feel the same are one variant, and `net/bedrock/custom_blocks.rs` turns the variants into permutations. Ask `BedrockClient::known_blocks` for the id of a state, because two clients can know different blocks. **Anything new that sends a block to Bedrock has to do that.** A packet with an id that a client doesn't know shows a wrong block.

### What else to know

- `puffkin_data::custom_block` keeps them, with ids after the built-in ones until the server stops. The states of all packs together can be 27,695.
- Worlds save them by name. If the pack is gone, the block stays as bedrock with its name and properties, and is back with its pack.
- **Code that asks for a block of the game uses `block.works_like(&Block::CHEST)`,** not `==`, and sets states of the block that it got, not of the constant. Otherwise an added block does nothing or turns into its base. `added_blocks_work_like_their_base` in `puffkin-content` tries all behaviours with an added block.
- Stages that the game looks up by name don't exist for them: copper doesn't weather, an axe doesn't strip logs, and coral doesn't die. Concrete powder hardens if the pack has the same name without `_powder`.
- These can't be a base, because the game finds other parts of them by name, or clients open their screen by themselves: `Block::can_be_base` has the list. Redstone dust, flower pots, command blocks and the plants that grow in segments are on it. Blocks without an item, such as fire and wall torches, can't be one either.
- The torches, signs and banners that packs add only stand, because the one on the wall is another block.
- The creative inventory lists none of them, on Java and on Bedrock. `/give` has them all.
- Where the base turns into another block, so does the added one, and that is the block of the game: a budding amethyst grows the buds of the game, and grass becomes dirt.

## Mobs

`data/<namespace>/entity/<name>.json` has a `base`, a mob of the game. The new mob works like it: AI, size, what it eats, what it can carry and who can ride it. Everything else is optional.

```json
{
  "base": "husk",
  "attributes": {"max_health": 60, "attack_damage": 6, "scale": 1.3},
  "experience": 12,
  "sounds": {
    "ambient": "my_pack:golem.ambient",
    "hurt": "block.stone.hit",
    "death": "my_pack:golem.death"
  },
  "spawns": [
    {"biomes": ["desert", "#is_badlands"], "weight": 20, "count": {"min": 1, "max": 3}}
  ]
}
```

- `attributes` can be those that the base has. Some bases set their own when they appear, and then these don't count: horses, goats, hoglins, slimes, magma cubes, phantoms, wither skeletons and tamed wolves, each for a few of them.
- `spawns` adds the mob to those of a biome. It appears where and when its base would. Zombies have a weight of about 100.
- Its loot is in `loot_table/entities/<name>.json`, otherwise it drops what its base does. It is in all entity tags of its base, and packs can add it to others.
- Language files name it with `entity.<namespace>.<name>`. Without one, `stone_golem` is "Stone Golem".
- An egg is an item with the base `husk_spawn_egg` and the component `"entity_data": {"id": "my_pack:golem"}`. Without one, picking the mob gives the egg of the base that spawns it.
- `/summon`, `/kill @e[type=...]`, spawners and everything else take its name. In plugins, `world.spawn_entity_by_name` does, and `entity.get_type_name` returns it. Another AI comes from a plugin, as for the mobs of the game.
- It always stays what it is, also where its base would turn into another mob, and its young are of the same kind.
- The ender dragon and everything that is no mob can't be a base.

### How Java players see it

Without `java` they see the base. With it, the mob itself is invisible and the server puts item displays on it. Players need no mod, only the resource pack.

```json
{
  "base": "husk",
  "java": {
    "parts": [
      {"model": "my_pack:entity/golem_head", "pivot": [8, 24, 8], "moves": "head"},
      {"model": "my_pack:entity/golem_left_leg", "pivot": [10, 12, 8], "moves": "walk"},
      {"model": "my_pack:entity/golem_right_leg", "pivot": [6, 12, 8], "moves": "walk_opposite"}
    ]
  }
}
```

- `model` is the item model of the body, `assets/<namespace>/items/entity/<name>.json` if it isn't there. Each of `parts` is another one that turns by itself around its `pivot`. 16 are possible, and each one is an entity for the clients, so a few are better.
- All models are drawn where they are in the mob. 16 pixels are a block, the feet are at `[8, 0, 8]` and the front is the north side. `scale` makes them larger. The attribute `scale` does too, together with the mob.
- A model can choose with `minecraft:custom_model_data`. Its flags say whether the mob walks, attacks, is hurt and is a baby, in this order. A model with the tint source `minecraft:custom_model_data` turns red when the mob is hurt.
- Textures have to be in `textures/item` or `textures/block`, because the client only has those for items. A side with more than 16 pixels needs its `uv`, which Blockbench writes.
- Camels can't have a look of their own. Their two seats would move the models.

What a client cannot do:

- The mob has no shadow. Players see its name from afar like one that is always visible.
- What the base wears or holds is missing. The eyes of spiders, endermen and phantoms still glow, because clients draw them on invisible mobs too.
- Spectators see the base half transparent next to the models.

Players with a game older than 1.21.2 see the base.

### How Bedrock players see it

Their clients learn of mobs when they join, so they get an actor of its own with a real model. They need the files that Blockbench exports for a "Bedrock Entity", next to the JSON:

| File | What it is |
| :-- | :-- |
| `<name>.png` | The texture |
| `<name>.geo.json` | The model. The format with `minecraft:geometry` |
| `<name>.animation.json` | The animations, if it has any |

- Names in the files don't matter, the server gives them others. Only the last part of the name of an animation does: `idle`, `walk` and `attack` play. The log names all others.
- Without a `walk`, the bones `leg0` to `leg3`, `leftLeg`, `rightLeg`, `leftArm` and `rightArm` swing like those of the game. A bone `head` always looks where the mob does.
- `scale` in `attributes` makes it larger. Clients turn it red when it is hurt and let it fall over by themselves.
- Without the files players see the base, and so do those who joined before a reload added it.
- Whoever joins without the pack of the server doesn't see such a mob at all, and the client doesn't tell the server.

`net/bedrock/custom_mobs.rs` makes the files for the pack of these clients. `BedrockClient::known_mobs` says which mobs a client knows.

### What else to know

- `puffkin_data::custom_mob` keeps them as `EntityType`s until the server stops. A change to one takes a restart.
- **An added mob is equal to its base.** Its type has the same `id`, so `entity_type == &EntityType::HUSK` is true for it and clients can show it. Use `is_exactly` to tell them apart, `full_name()` for everything that is saved or that somebody reads, and `is_named` for conditions of packs.
- Worlds save them by name. If the pack is gone, the mob waits in its chunk and is back with its pack.
- Code that makes another mob of the same kind, such as young ones, takes the `entity_type` of the one that is there, not the constant.
- `world/mob_displays.rs` has the displays for Java. They are only packets, so nothing ticks, finds or saves them.
- Bukkit plugins see the base.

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
2. **Try blocks with a real Bedrock client**: pictures and their direction, shapes, mining, sounds and the item in the hand. Tests compare what the client learns with how the original server describes its own blocks. After that, a model file for blocks whose shape is not that of their base.
3. **Try mobs with a real Bedrock client**: model, direction, animations, size and name. With Java 26.4.1 all of that works. Riding one is not tried on either.

## Found on the way

- `puffkin:crafter_crafts_into_chest` only passed without rotation, because the test did not turn its crafter. The helpers can do that with `rotated`. Many older tests have the same mistake.
