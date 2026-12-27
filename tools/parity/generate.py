"""Makes scenarios for everything that vanilla has a list of: blocks, entities, loot, commands, recipes.

They have Soulshale's format and vanilla records what has to happen, so nothing here says what is
right. See "Our own scenarios" in README.md.
"""

import collections
import json
import struct
import zipfile
from pathlib import Path

ARGUMENTS = json.loads(Path(__file__).with_name("command_arguments.json").read_text(encoding="utf-8"))
REGION = [[0, -61, 0], [15, -50, 15]]
GROUND = [{"op": "fill", "from": [0, -61, 0], "to": [15, -61, 15], "block": "minecraft:grass_block"}]
# Walls and a ceiling to put blocks on.
WALLS = [
    *GROUND,
    {"op": "fill", "from": [7, -60, 3], "to": [8, -57, 3], "block": "minecraft:stone"},
    {"op": "fill", "from": [3, -60, 7], "to": [3, -57, 8], "block": "minecraft:stone"},
    {"op": "fill", "from": [2, -55, 12], "to": [12, -55, 13], "block": "minecraft:stone"},
]
SIDES = [
    ([7, -59, 3], "south"),
    ([8, -59, 3], "north"),
    ([3, -59, 7], "east"),
    ([3, -59, 8], "west"),
    ([5, -55, 12], "down"),
    ([12, -61, 5], "up"),
    ([12, -61, 7], "up"),
]
# Properties that depend on where a player looks.
TURNED = {"facing", "axis", "rotation", "orientation", "shape", "north", "face", "vertical_direction"}
# What players use on blocks and entities.
TOOLS = (
    "air iron_axe iron_hoe iron_shovel iron_pickaxe shears brush honeycomb glass_bottle bucket water_bucket "
    "powder_snow_bucket flint_and_steel bone_meal potion wheat_seeds carrot red_dye glow_ink_sac book ender_eye lead "
    "music_disc_cat leather_boots white_banner debug_stick"
).split()
FOOD = (
    "wheat carrot apple golden_apple golden_carrot golden_dandelion wheat_seeds torchflower_seeds cod salmon "
    "tropical_fish_bucket beef rotten_flesh bamboo sweet_berries glow_berries seagrass slime_ball spider_eye hay_block "
    "cactus crimson_fungus warped_fungus dandelion snowball bone cookie sugar poisonous_potato magma_cream"
).split()
GEAR = (
    "shears bucket water_bucket bowl glass_bottle lead name_tag saddle iron_horse_armor wolf_armor white_carpet chest "
    "red_dye brush honeycomb iron_axe iron_ingot gold_ingot emerald flint_and_steel potion stick egg suspicious_stew"
).split()
DAMAGE = (
    "in_fire lava drown fall cactus explosion magic wither freeze sonic_boom arrow mob_attack thorns falling_anvil "
    "lightning_bolt generic"
).split()
MOBS = [4.5, 7.5, 10.5]
MINED_WITH = (
    ("air", ""),
    ("iron_pickaxe", ""),
    ("iron_axe", ""),
    ("iron_shovel", ""),
    ("iron_hoe", ""),
    ("iron_sword", ""),
    ("shears", ""),
    ("diamond_pickaxe", "{enchantments:{silk_touch:1}}"),
    ("diamond_pickaxe", "{enchantments:{fortune:3}}"),
)
FACES = ("east", "up", "west", "south", "north")
# Commands that stop the server, change its files or need the internet.
NOT_IN_SCENARIOS = (
    "ban ban-ip banlist debug deop fetchprofile jfr kick op pardon pardon-ip perf publish reload return save-all "
    "save-off save-on setidletimeout stop transfer unpublish version whitelist"
).split()
BEFORE_COMMANDS = (
    "scoreboard objectives add obj dummy",
    'scoreboard objectives add more dummy "More"',
    "scoreboard players set steve obj 5",
    "team add red",
    "team add blue",
    "team join red steve",
    'bossbar add minecraft:b "Boss"',
    "data merge storage minecraft:s {a:{b:[1,2,3]},list:[{x:1,y:2},{x:2}],Items:[{count:3}]}",
    'data merge storage minecraft:t {a:5,q:"abc"}',
    "stopwatch create minecraft:s",
    "item replace entity steve hotbar.0 with stone 5",
)


def command(tick, text):
    return {"tick": tick, "op": "command", "command": text}


def entity(name, kind, pos, seed, **more):
    return {"name": name, "type": f"minecraft:{kind}", "pos": pos, "rot": [0, 20], "seed": seed, **more}


def steve(pos=(8.5, -60, 8.5), **more):
    return entity("steve", "player", list(pos), 1, **more)


def chunked(values, size):
    return [values[i : i + size] for i in range(0, len(values), size)]


def short(name):
    return name.removeprefix("minecraft:").replace("/", "_")


def blocks(blocks):
    """One block of every class: placed, next to changes, touched, without support and used."""
    seen = set()
    for block, about in blocks.items():
        if about["class"] in seen or block.endswith("air"):
            continue
        seen.add(about["class"])
        name, item = short(block), about["item"]
        if item != "minecraft:air":
            views = ((0, -60), (90, 0), (180, 30), (270, 60))
            for yaw, pitch in views if TURNED & set(about["properties"]) else views[2:3]:
                actions = [
                    command(1, f"tp steve 8.5 -60 8.5 {yaw} {pitch}"),
                    command(1, "fill 10 -60 10 13 -60 13 water"),
                ]
                for j, (pos, face) in enumerate([*SIDES, ([11, -61, 11], "up")]):
                    use = {"op": "use", "entity": "steve", "pos": pos, "face": face, "item": item}
                    actions += [{"tick": 2 + j, **use}, {"tick": 12 + j, **use}]
                yield f"block_{name}_placed_{yaw}", {
                    "ticks": 24, "setup": WALLS, "player_state": True, "level_rng": True,
                    "entities": [steve()], "actions": actions,
                }  # fmt: skip
        states = [block]
        states += [f"{block}[{key}={value}]" for key, values in about["properties"].items() for value in values[:8]]
        # Three blocks apart, so that they don't change each other.
        places = [(i % 5 * 3 + 1, i // 5 * 3 + 1) for i in range(min(len(states), 25))]
        at = lambda dx, dy, dz, block: [f"setblock {x + dx} {dy - 60} {z + dz} {block}" for x, z in places]
        changes = {
            "neighbour": {
                5: at(0, 0, 1, "stone"),
                9: at(0, 0, 1, "air"),
                12: at(0, 1, 0, "stone"),
                16: at(0, 1, 0, "air"),
            },
            "powered": {5: at(1, 0, 0, "redstone_block"), 15: at(1, 0, 0, "air")},
            "random_ticks": {5: ["gamerule random_tick_speed 1000"], 25: ["gamerule random_tick_speed 0"]},
            "wet": {5: at(0, 1, 0, "water"), 25: at(0, 1, 0, "air")},
            "burning": {5: at(1, 0, 0, "fire"), 6: ["gamerule random_tick_speed 100"]},
            "unsupported": {5: at(0, -1, 0, "air"), 12: ["fill 0 -60 0 15 -59 15 air destroy"]},
            "blown_up": {5: ["summon tnt 7 -59 7 {fuse:1}", "summon tnt 12 -59 12 {fuse:2}"]},
            "touched": {5: [f"summon pig {x}.5 -58.5 {z}.5" for x, z in places[::3]]},
            "shot": {5: [f"summon arrow {x}.5 -57 {z}.5 {{Motion:[0d,-1.5d,0d]}}" for x, z in places]},
            "hit_by_wind": {5: [f"summon wind_charge {x}.5 -57 {z}.5 {{Motion:[0d,-1.5d,0d]}}" for x, z in places]},
        }
        for change, ticks in changes.items():
            placed = [f"setblock {x} -60 {z} {state}" for (x, z), state in zip(places, states)]
            yield f"block_{name}_{change}", {
                "ticks": 45, "setup": GROUND, "level_rng": True, "block_entities": True,
                "rules": {"random_tick_speed": "0"}, "entities": [],
                "actions": [command(tick, line) for tick, lines in ({1: placed} | ticks).items() for line in lines],
            }  # fmt: skip
        actions = [command(1, "effect give steve haste infinite 255")]
        for i, (tool, components) in enumerate(MINED_WITH):
            x, z = i % 3 * 5 + 2, i // 3 * 5 + 1
            actions.append(command(1, f"setblock {x} -60 {z} {states[i * 3 % len(states)]}"))
            actions.append(command(3 + i * 2, f"tp steve {x}.5 -60 {z + 2}.2 180 35"))
            mine = {"op": "attack", "entity": "steve", "pos": [x, -60, z], "face": "south", "item": f"minecraft:{tool}"}
            actions.append({"tick": 4 + i * 2, **mine, **({"components": components} if components else {})})
        yield f"block_{name}_mined", {
            "ticks": 30, "setup": GROUND, "player_state": True, "level_rng": True, "block_entities": True,
            "entities": [steve()], "actions": actions,
        }  # fmt: skip
        for part, tools in enumerate(chunked(TOOLS, 12)):
            actions = []
            for i, tool in enumerate(tools):
                x, z = i % 4 * 4 + 1, i // 4 * 5 + 2
                actions.append(command(1, f"setblock {x} -60 {z} {states[i * 2 % len(states)]}"))
                actions.append(command(2 + i * 2, f"tp steve {x}.5 -60 {z + 1}.6 180 35"))
                use = {"op": "use", "entity": "steve", "pos": [x, -60, z], "face": "south", "item": f"minecraft:{tool}"}
                actions.append({"tick": 3 + i * 2, **use})
            yield f"block_{name}_used_{part}", {
                "ticks": 35, "setup": GROUND, "player_state": True, "level_rng": True, "block_entities": True,
                "entities": [steve(game_mode="survival")], "actions": actions,
            }  # fmt: skip


def structures(blocks):
    """Blocks of every class, saved in a structure and loaded turned and mirrored."""
    turned = {about["class"]: name for name, about in blocks.items() if about["properties"]}
    turns = ("rotation:CLOCKWISE_90", "rotation:CLOCKWISE_180", "rotation:COUNTERCLOCKWISE_90")
    size = 'name:"minecraft:turned",sizeX:8,sizeY:1,sizeZ:8,posY:2'
    for part, some in enumerate(chunked(sorted(turned.values()), 32)):
        actions = []
        for i, block in enumerate(some):
            values = [(key, one) for key, one in blocks[block]["properties"].items() if key != "waterlogged"]
            state = ",".join(f"{key}={one[(i + 1) % len(one)]}" for key, one in values)
            actions.append(command(1, f"setblock {i % 8} -58 {i // 8 * 2} {block}[{state}] strict"))
        actions.append(command(2, f"setblock 0 -60 0 structure_block[mode=save]{{mode:SAVE,posX:0,posZ:0,{size}}}"))
        actions.append(command(3, "setblock 1 -60 0 redstone_block"))
        for i, turn in enumerate((*turns, "mirror:LEFT_RIGHT", "mirror:FRONT_BACK")):
            tick, load = 5 + i * 3, f"{{mode:LOAD,posX:8,posZ:8,{turn},{size}}}"
            actions.append(command(tick, "fill 0 -60 0 15 -58 15 air strict"))
            actions.append(command(tick, f"setblock 0 -60 0 structure_block[mode=load]{load}"))
            actions.append(command(tick + 1, "setblock 1 -60 0 redstone_block"))
        yield f"structure_turned_{part}", {
            "ticks": 25, "block_entities": True, "level_rng": True, "entities": [], "actions": actions,
        }  # fmt: skip


def entities(entities):
    """Every mob by day and night, fed, used and hurt, and every other entity."""
    for kind, living in entities.items():
        name = short(kind)
        mobs = [entity(f"mob{i}", name, [x, -60, 5.5], 10 + i) for i, x in enumerate(MOBS)]
        world = {"region": [[0, -61, 0], [15, -45, 15]], "level_rng": True}
        one = f"@e[type={name},limit=1,sort=nearest]"
        if not living:
            yield f"entity_{name}", {
                **world, "ticks": 100, "setup": WALLS, "entities": [steve(client=True)],
                "actions": [
                    command(1, f"summon {name} 5 -58 5"),
                    command(2, f"summon {name} 6 -57 9 {{Motion:[0.2d,0.3d,0.1d]}}"),
                    command(20, f"damage {one} 1 player_attack by steve"),
                    command(40, f"ride steve mount {one}"),
                    command(60, "ride steve dismount"),
                    command(80, f"damage {one} 100 explosion"),
                    command(90, f"kill @e[type={name}]"),
                ],
            }  # fmt: skip
            continue
        for time, label in ((1000, "day"), (18000, "night")):
            yield f"mob_{name}_{label}", {
                **world, "ticks": 200, "time": time, "setup": WALLS,
                "entities": [steve((12.5, -60, 12.5), client=True), *mobs], "actions": [],
            }  # fmt: skip
        places = [(x, z) for z in (3, 8, 12) for x in (2, 7, 12)]
        yield f"mob_{name}_spawned", {
            **world, "ticks": 40, "time": 18000, "difficulty": "hard", "setup": GROUND, "entities": [],
            "actions": [command(2 + i, f"summon {name} {x} -60 {z}") for i, (x, z) in enumerate(places)],
        }  # fmt: skip
        love = f"execute as @e[type={name}] run data merge entity @s {{InLove:600,Age:0}}"
        yield (
            f"mob_{name}_in_love",
            {**world, "ticks": 150, "setup": GROUND, "entities": mobs, "actions": [command(2, love)]},
        )
        near = [{**mob, "pos": [7.5 + i, -60, 10.5]} for i, mob in enumerate(mobs)]
        for label, items in (("fed", FOOD), ("used", GEAR)):
            for part, some in enumerate(chunked(items, 10)):
                interact = {"op": "interact", "entity": "steve", "count": 3}
                yield f"mob_{name}_{label}_{part}", {
                    **world, "ticks": 60, "time": 1000, "player_state": True, "setup": GROUND,
                    "entities": [steve(game_mode="survival"), *near],
                    "actions": [
                        {"tick": 2 + i * 3, **interact, "target": f"mob{i % 3}", "item": f"minecraft:{item}"}
                        for i, item in enumerate(some)
                    ],
                }  # fmt: skip
        for part, some in enumerate(chunked(DAMAGE, 8)):
            actions = [command(2 + i * 10, f"damage {one} 1 {kind} by steve") for i, kind in enumerate(some)]
            actions += [command(82, f"damage {one} 5000 {some[0]} by steve"), command(84, f"kill {one}")]
            yield (
                f"mob_{name}_hurt_{part}",
                {**world, "ticks": 105, "setup": GROUND, "entities": [steve(), *mobs], "actions": actions},
            )


def items(items):
    """Every item, used by a player and dispensed. Plain blocks only do something when dispensed."""
    used = [
        item for item, kind in items.items() if kind != "net.minecraft.world.item.BlockItem" and item != "minecraft:air"
    ]
    used += [
        item for item, kind in items.items() if kind == "net.minecraft.world.item.BlockItem" and short(item) in FOOD
    ]
    for part, some in enumerate(chunked(used, 6)):
        actions = []
        for i, item in enumerate(some):
            actions.append({"tick": 2 + i * 40, "op": "use_item", "entity": "steve", "item": item, "count": 2})
            actions.append({"tick": 35 + i * 40, "op": "release_item", "entity": "steve"})
        yield f"item_used_{part}", {
            "ticks": len(some) * 40 + 5, "setup": WALLS, "player_state": True, "level_rng": True,
            "entities": [{**steve(game_mode="survival", food=10), "rot": [0, -20]}], "actions": actions,
        }  # fmt: skip
    for part, some in enumerate(chunked([item for item in items if item != "minecraft:air"], 16)):
        actions = []
        for i, item in enumerate(some):
            x, z = i % 4 * 4, i // 4 * 4 + 1
            content = f'{{Items:[{{Slot:0b,id:"{item}",count:2}}]}}'
            actions.append(command(1, f"setblock {x} -60 {z} dispenser[facing={FACES[(i + part) % 5]}]{content}"))
            actions += [
                command(tick, f"setblock {x} -61 {z} {block}") for tick, block in ((3, "redstone_block"), (10, "stone"))
            ]
        yield f"item_dispensed_{part}", {
            "ticks": 25, "setup": GROUND, "block_entities": True, "level_rng": True, "entities": [], "actions": actions,
        }  # fmt: skip


def varint(value):
    out = b""
    while value > 127:
        out += bytes([value & 127 | 128])
        value >>= 7
    return out + bytes([value])


def packet(tick, name, data=b"", **more):
    return {"tick": tick, "op": "packet", "entity": "steve", "packet": name, "data": data.hex(), **more}


def click(tick, menu, slot, button, kind):
    """`kind` counts like `ContainerInput`."""
    data = varint(menu) + b"\0" + struct.pack(">hB", slot, button) + varint(kind) + b"\0\0"
    return packet(tick, "container_click", data)


PICK_UP, QUICK_MOVE, SWAP, CLONE, THROW, QUICK_CRAFT, PICK_UP_ALL = range(7)
# How many slots a menu has before those of the player, and what is worth moving into it.
MENUS = {
    "chest": (27, "stone dirt iron_sword bundle"),
    "shulker_box": (27, "stone dirt shulker_box bundle"),
    "hopper": (5, "stone dirt"),
    "dispenser": (9, "arrow stone"),
    "crafter": (9, "stick coal"),
    "crafting_table": (10, "oak_planks stick coal iron_ingot"),
    "furnace": (3, "raw_iron beef coal bucket lava_bucket"),
    "blast_furnace": (3, "raw_iron coal"),
    "smoker": (3, "beef coal"),
    "brewing_stand": (5, "potion glass_bottle nether_wart blaze_powder splash_potion"),
    "enchanting_table": (2, "diamond_sword book lapis_lazuli"),
    "anvil": (3, "iron_sword iron_ingot name_tag"),
    "grindstone": (3, "iron_sword iron_sword"),
    "loom": (4, "white_banner red_dye creeper_banner_pattern"),
    "cartography_table": (3, "map paper glass_pane"),
    "stonecutter": (2, "stone sandstone"),
    "smithing_table": (4, "netherite_upgrade_smithing_template diamond_sword netherite_ingot"),
    "beacon": (1, "iron_ingot emerald"),
}


def menus():
    """Every menu with every kind of click."""
    for block, (slots, content) in MENUS.items():
        content = content.split()
        inventory = [[i, f"minecraft:{content[i % len(content)]}", 1 + i % 4] for i in range(0, 36, 2)]
        world = {
            "setup": [*GROUND, {"op": "set", "pos": [8, -60, 10], "block": f"minecraft:{block}"}],
            "player_state": True, "block_entities": True, "level_rng": True,
            "entities": [steve(inventory=inventory, client=True)],
        }  # fmt: skip
        opened = {"tick": 1, "op": "use", "entity": "steve", "pos": [8, -60, 10], "face": "north"}
        everything = range(slots + 36)
        clicks = {
            "moved": [(slot, 0, QUICK_MOVE) for slot in [*everything[slots:], *everything]],
            "picked": [(slot, slot % 2, PICK_UP) for slot in [*everything[slots:], *everything]] + [(-999, 0, PICK_UP)],
            "swapped": [(slot, slot % 9, SWAP) for slot in everything] + [(0, 40, SWAP), (slots, 40, SWAP)],
            "thrown": [(slot, slot % 2, THROW) for slot in reversed(everything)],
            "dragged": [
                click
                for start, button in ((slots, 0), (slots + 2, 1), (slots + 4, 0))
                for click in [
                    (start, 0, PICK_UP), (-999, button * 4, QUICK_CRAFT),
                    *((slot, button * 4 + 1, QUICK_CRAFT) for slot in (0, 1, start + 1, start + 3)),
                    (-999, button * 4 + 2, QUICK_CRAFT), (start + 1, 0, PICK_UP), (start + 1, 0, PICK_UP_ALL),
                ]
            ],
        }  # fmt: skip
        for kind, some in clicks.items():
            actions = [opened, *(click(2 + i // 2, 1, *one) for i, one in enumerate(some))]
            end = 3 + len(some) // 2
            actions.append(packet(end, "container_close", b"\1"))
            yield f"menu_{block}_{kind}", {**world, "ticks": end + 5, "actions": actions}
        # The first slots of the inventory are full, then all of them, so nothing finds a place.
        mine = [click(2 + i, 1, slots + 27 + i * 2, 0, QUICK_MOVE) for i in range(3)]
        stuck = [
            click(12 + i // 2, 1, slot, 0, QUICK_MOVE) for i, slot in enumerate([*range(slots), slots, slots + 27])
        ]
        fill = [command(8, f"item replace entity steve container.{i} with dirt 64") for i in range(36)]
        room = [command(40, f"item replace entity steve container.{i} with stick 64") for i in (0, 9)]
        room += [command(tick, f"item replace entity steve container.{i} with air") for tick, i in ((42, 1), (46, 10))]
        between = [click(tick, 1, slot, 0, QUICK_MOVE) for tick, slot in ((44, slots), (48, slots + 27), (50, 0))]
        actions = [opened, *mine, *fill, *stuck, *room, *between]
        yield f"menu_{block}_full", {**world, "ticks": 55, "actions": actions}


def loot(jar):
    """Every loot table, ten at a time."""
    folder, groups = "data/minecraft/loot_table/", collections.defaultdict(list)
    for path in sorted(jar.namelist()):
        if path.startswith(folder) and path.endswith(".json"):
            table = path.removeprefix(folder).removesuffix(".json")
            groups[table.split("/")[0]].append(table)
    for group, tables in groups.items():
        for part, some in enumerate(chunked(tables, 10)):
            yield f"loot_{group}_{part}", {
                "ticks": 4, "block_entities": True, "feedback": True, "level_rng": True, "entities": [],
                "setup": [{"op": "set", "pos": [x, -60, 0], "block": "minecraft:barrel"} for x in range(len(some))],
                "actions": [command(1, f"loot insert {x} -60 0 loot minecraft:{one}") for x, one in enumerate(some)],
            }  # fmt: skip


def command_lines(tree):
    """Every form of every command, with changing values for its arguments."""
    used, lines = collections.Counter(), collections.defaultdict(list)

    def value(name, argument):
        kind = argument["type"].removeprefix("minecraft:")
        registry = argument.get("registry", "").removeprefix("minecraft:")
        known = ARGUMENTS["registries"].get(registry) or ARGUMENTS["names"].get(name) or ARGUMENTS["types"][kind]
        used[name, kind] += 1
        return known[(used[name, kind] - 1) % len(known)]

    def walk(node, words, root):
        for name, child in node.get("children", {}).items():
            if (root or name) in NOT_IN_SCENARIOS:
                continue
            argument = child.get("argument")
            word = value(name, argument) if argument else name
            if child.get("executable"):
                lines[root or name].append(" ".join([*words, word]))
                if argument:
                    lines[root or name].append(" ".join([*words, value(name, argument)]))
            walk(child, [*words, word], root or name)

    walk(tree, [], None)
    extra = ARGUMENTS["extra"]
    lines["execute"] += [f"execute {part} run say x" for part in extra["execute"]]
    lines["selector"] = [f"tag {selector} add t{i}" for i, selector in enumerate(extra["selector"])]
    lines["spreadplayers"] += [f"spreadplayers {part}" for part in extra["spreadplayers"]]
    return lines


def commands(tree):
    setup = {(3, 3): "chest", (5, 3): "barrel", (9, 9): "oak_log", (4, 2): "furnace"}
    world = {
        "dimensions": True, "feedback": True, "scores": True, "progress_state": True, "player_state": True,
        "block_entities": True, "level_rng": True, "rules": {"spawn_monsters": "false"},
        "setup": [{"op": "set", "pos": [x, -60, z], "block": f"minecraft:{block}"} for (x, z), block in setup.items()],
        "entities": [
            steve(client=True),
            entity("pig", "pig", [5.5, -60, 6.5], 3),
            entity("zombie", "zombie", [11.5, -60, 3.5], 4),
        ],
    }  # fmt: skip
    before = [command(1, line) for line in BEFORE_COMMANDS]
    yield "command_preparation", {**world, "ticks": 3, "actions": before}
    for root, lines in command_lines(tree).items():
        for part, some in enumerate(chunked(list(dict.fromkeys(lines)), 8)):
            actions = [*before]
            for i, line in enumerate(some):
                by_player = i % 2 and root != "execute"
                actions.append(command(2 + i, f"execute as steve at steve run {line}" if by_player else line))
            yield f"command_{root}_{part}", {**world, "ticks": 14, "prepared": 1, "actions": actions}


class Recipes:
    """Every recipe, in crafters and furnaces."""

    def __init__(self, jar):
        self.jar = jar
        self.by_type = collections.defaultdict(list)
        for path in sorted(jar.namelist()):
            if path.startswith("data/minecraft/recipe/") and path.endswith(".json"):
                recipe = json.loads(jar.read(path))
                self.by_type[recipe["type"].removeprefix("minecraft:")].append(recipe)

    def item(self, ingredient, index=0):
        """One of the items that fit, another one for each index."""
        if isinstance(ingredient, list):
            return self.item(ingredient[index % len(ingredient)], index)
        if not ingredient.startswith("#"):
            return ingredient
        tag = ingredient.removeprefix("#minecraft:")
        values = json.loads(self.jar.read(f"data/minecraft/tags/item/{tag}.json"))["values"]
        value = values[index % len(values)]
        return self.item(value if isinstance(value, str) else value["id"], index)

    def grids(self):
        for recipe in self.by_type["crafting_shaped"]:
            cells = [(y * 3 + x, key) for y, row in enumerate(recipe["pattern"]) for x, key in enumerate(row)]
            yield "shaped", {cell: self.item(recipe["key"][key], cell) for cell, key in cells if key != " "}
        for recipe in self.by_type["crafting_shapeless"]:
            yield "shapeless", {i: self.item(one, i) for i, one in enumerate(recipe["ingredients"])}
        for recipe in self.by_type["crafting_transmute"]:
            yield "special", {0: self.item(recipe["input"]), 1: self.item(recipe["material"])}
        for recipe in self.by_type["crafting_dye"]:
            yield "special", {0: self.item(recipe["target"]), 1: "red_dye", 2: "blue_dye"}
        content = '{title:"t",author:"a",generation:%d,pages:["p"]}'
        book = f'written_book",count:1,components:{{"written_book_content":{content}}},x:"'
        star = 'firework_star",count:1,components:{"firework_explosion":{shape:"star",colors:[I;255]}},x:"'
        banner = '%s",count:1,components:{"banner_patterns":[{pattern:"creeper",color:"red"}]},x:"'
        sword = 'iron_sword",count:1,components:{"damage":%d,"enchantments":{"vanishing_curse":1}},x:"'
        potion = 'lingering_potion",count:1,components:{"potion_contents":{potion:"poison"}},x:"'
        yield "special", {0: book % 0, 1: "writable_book", 2: "writable_book"}
        yield "special", {0: book % 2, 1: "writable_book"}
        yield "special", {0: banner % "white_banner", 1: "white_banner"}
        yield "special", {0: "shield", 1: banner % "red_banner"}
        yield "special", {1: "brick", 3: "angler_pottery_sherd", 5: "brick", 7: "skull_pottery_sherd"}
        yield "special", {0: "paper", 1: "gunpowder", 2: "gunpowder", 3: star}
        yield (
            "special",
            {0: "gunpowder", 1: "red_dye", 2: "blue_dye", 3: "diamond", 4: "glowstone_dust", 5: "fire_charge"},
        )
        yield "special", {0: "gunpowder", 1: "lime_dye", 2: "creeper_head"}
        yield "special", {0: star, 1: "cyan_dye", 2: "pink_dye"}
        yield "special", {0: sword % 100, 4: sword % 200}
        yield "special", {i: "arrow" for i in range(9)} | {4: potion}

    def scenarios(self):
        groups = collections.defaultdict(list)
        for group, grid in self.grids():
            items = ",".join(f'{{Slot:{slot}b,id:"{item}",count:1}}' for slot, item in grid.items())
            groups[group].append(items)
        for group, grids in groups.items():
            for part, some in enumerate(chunked(grids, 16)):
                actions = []
                for i, items in enumerate(some):
                    x, z = i % 4 * 4 + 1, i // 4 * 4 + 1
                    actions.append(command(1, f"setblock {x} -59 {z} crafter[orientation=up_north]{{Items:[{items}]}}"))
                    actions.append(command(3, f"setblock {x + 1} -59 {z} redstone_block"))
                yield f"recipe_{group}_{part}", {
                    "ticks": 15, "block_entities": True, "level_rng": True, "entities": [], "actions": actions,
                }  # fmt: skip
        for kind, block in (("smelting", "furnace"), ("blasting", "blast_furnace"), ("smoking", "smoker")):
            for part, some in enumerate(chunked(self.by_type[kind], 9)):
                actions = []
                for i, recipe in enumerate(some):
                    input = f'{{Slot:0b,id:"{self.item(recipe["ingredient"])}",count:2}}'
                    items = f'Items:[{input},{{Slot:1b,id:"coal",count:1}}]'
                    actions.append(command(1, f"setblock {i % 3 * 3} -60 {i // 3 * 3} {block}{{{items}}}"))
                yield f"recipe_{kind}_{part}", {
                    "ticks": 210, "block_entities": True, "entities": [], "actions": actions,
                }  # fmt: skip
        for part, some in enumerate(chunked(self.by_type["brewing"], 16)):
            actions = []
            for i, recipe in enumerate(some):
                bottle, reagent = recipe["input"], self.item(recipe["reagent"]["item"])
                potion = bottle.get("potion_contents", {}).get("potions", "minecraft:water")
                contents = f'components:{{"potion_contents":{{potion:"{potion}"}}}}'
                items = f'{{Slot:0b,id:"{bottle["item"]}",count:1,{contents}}},{{Slot:3b,id:"{reagent}",count:1}}'
                items = f'Items:[{items},{{Slot:4b,id:"blaze_powder",count:1}}]'
                actions.append(command(1, f"setblock {i % 4 * 3} -60 {i // 4 * 3} brewing_stand{{{items}}}"))
            yield f"recipe_brewing_{part}", {
                "ticks": 410, "block_entities": True, "level_rng": True, "entities": [], "actions": actions,
            }  # fmt: skip
        actions = []
        for i, recipe in enumerate(self.by_type["campfire_cooking"]):
            items = f'Items:[{{Slot:0b,id:"{self.item(recipe["ingredient"])}",count:1}}]'
            times = "CookingTimes:[I;590,0,0,0],CookingTotalTimes:[I;600,0,0,0]"
            actions.append(command(1, f"setblock {i % 5 * 3} -60 {i // 5 * 3} campfire{{{items},{times}}}"))
        yield (
            "recipe_campfire",
            {"ticks": 40, "block_entities": True, "level_rng": True, "entities": [], "actions": actions},
        )


def scenarios(jar, lists, tree):
    """All of them as `(name, scenario)`."""
    recipes = Recipes(jar).scenarios()
    made = (
        blocks(lists["blocks"]),
        structures(lists["blocks"]),
        entities(lists["entities"]),
        items(lists["items"]),
        menus(),
        loot(jar),
        commands(tree),
    )
    for made in (*made, recipes):
        yield from ((f"generated_{name}", {"region": REGION, "tier": "bulk", **scenario}) for name, scenario in made)


def write(server, lists, tree, others, folder, recorded):
    """Writes the scenarios and `others`, and forgets the recordings of those that changed."""
    folder.mkdir(parents=True, exist_ok=True)
    old = {path.stem for path in folder.glob("*.json")}
    with zipfile.ZipFile(server) as jar:
        for name, scenario in [*scenarios(jar, lists, tree), *others.items()]:
            old.discard(name)
            path, text = folder / f"{name}.json", json.dumps(scenario)
            if not path.exists() or path.read_text(encoding="utf-8") != text:
                path.write_text(text, encoding="utf-8")
                (recorded / f"{name}.exec").unlink(missing_ok=True)
    for name in old:
        (folder / f"{name}.json").unlink()
        (recorded / f"{name}.exec").unlink(missing_ok=True)
