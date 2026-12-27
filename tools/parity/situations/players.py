"""What players do on their own."""

import struct

from generate import GROUND, PICK_UP, click, command, entity, packet, steve, varint

from .common import alex, commands, held, le_float, mob, place, situation, text, used, used_on

POND = {"op": "fill", "from": [2, -62, 5], "to": [13, -61, 13], "block": "minecraft:water"}


@situation
def fishing():
    rod = "item replace entity steve weapon.mainhand with fishing_rod[enchantments={lure:3,luck_of_the_sea:3}]"
    actions = [command(1, rod)] + [used(tick) for start in range(2, 1100, 110) for tick in (start, start + 100)]
    more = {"setup": [*GROUND, POND], "player_state": True, "region": [[0, -63, 0], [15, -50, 15]]}
    return 1110, actions, {**more, "entities": [{**steve((8.5, -60, 3.5)), "rot": [0, 10]}]}


@situation
def bundle():
    inventory = [[9, "minecraft:bundle", 1], [10, "minecraft:stone", 40], [11, "minecraft:ender_pearl", 9]]
    inventory += [[12, "minecraft:iron_sword", 1], [13, "minecraft:red_bundle", 1], [14, "minecraft:shulker_box", 1]]
    left, right = 0, 1
    clicks = [(10, left), (9, left), (11, left), (9, left), (9, right), (20, left), (12, left), (9, left), (13, left)]
    clicks += [(9, left), (9, left), (9, right), (21, right), (14, left), (9, left), (22, left), (9, left), (20, right)]
    actions = [click(2 + i, 0, slot, button, PICK_UP) for i, (slot, button) in enumerate(clicks)]
    actions.append(packet(25, "bundle_item_selected", varint(9) + varint(1)))
    actions += [click(26, 0, 9, right, PICK_UP), click(27, 0, 23, left, PICK_UP)]
    return (
        60,
        [*actions, used(30, "bundle")],
        {"entities": [steve(client=True, inventory=inventory)], "player_state": True},
    )


@situation
def books():
    pages = varint(2) + text("first") + text("second")
    actions = commands(1, "item replace entity steve hotbar.0 with writable_book")
    actions.append(packet(2, "edit_book", varint(0) + pages + b"\0"))
    actions.append(packet(4, "edit_book", varint(0) + pages + b"\1" + text("Title")))
    actions += [used(6), used_on(8, [8, -61, 10], "lectern"), used_on(10, [8, -60, 10], "written_book", "north")]
    return (
        15,
        actions,
        {"entities": [steve(client=True, game_mode="survival")], "player_state": True, "block_entities": True},
    )


@situation
def creative_inventory():
    stack = lambda count, item: varint(count) + varint(item) + b"\0\0"
    actions = [
        packet(2 + i, "set_creative_mode_slot", struct.pack(">h", slot) + (stack(3, 1 + i) if i != 3 else b"\0"))
        for i, slot in enumerate((36, 9, 45, 36, -1, 5, 1, 60))
    ]
    blocks = "stone chest oak_door[half=upper] wheat white_bed redstone_wire player_head beehive".split()
    actions += commands(1, *(f"setblock {i + 4} -60 11 {block}" for i, block in enumerate(blocks)))
    actions += [packet(12 + i, "pick_item_from_block", place(i % 8 + 4, -60, 11) + bytes([i // 8])) for i in range(16)]
    actions += [
        packet(30, "pick_item_from_entity", b"\0\0", target="pig"),
        packet(31, "pick_item_from_entity", b"\0\1", target="boat"),
    ]
    others = [mob("pig", 6, 9), entity("boat", "oak_boat", [10.5, -60, 9.5], 4)]
    return 36, actions, {"entities": [steve(client=True, game_mode="creative"), *others], "player_state": True}


@situation
def survival_pick():
    inventory = [[0, "minecraft:dirt", 1], [20, "minecraft:stone", 5], [21, "minecraft:chest", 5]]
    actions = commands(1, "setblock 8 -60 11 stone", "setblock 9 -60 11 chest", "setblock 7 -60 11 sand")
    actions += [packet(3 + i, "pick_item_from_block", place(x, -60, 11) + b"\0") for i, x in enumerate((8, 9, 7, 8))]
    return (
        10,
        actions,
        {"entities": [steve(client=True, game_mode="survival", inventory=inventory)], "player_state": True},
    )


@situation
def settings():
    actions = commands(1, "op @a") + [
        packet(2, "change_difficulty", varint(3)),
        packet(3, "lock_difficulty", b"\1"),
        packet(4, "change_difficulty", varint(1)),
        *(packet(5 + i, "change_game_mode", varint(mode)) for i, mode in enumerate((1, 3, 0))),
    ]  # fmt: skip
    return (
        10,
        actions,
        {"entities": [steve(client=True, game_mode="survival"), mob("zombie", 3, 3)], "player_state": True},
    )


@situation
def spectating():
    actions = [packet(3, "spectator_action", target="pig"), packet(10, "teleport_to_entity", target="alex")]
    actions += [
        *commands(12, "spectate $pig steve"),
        *commands(20, "spectate"),
        *commands(22, "gamemode survival steve"),
    ]
    alex = entity("alex", "player", [3.5, -60, 12.5], 2)
    return (
        30,
        actions,
        {"entities": [steve(client=True, game_mode="spectator"), mob("pig", 10, 10), alex], "player_state": True},
    )


@situation
def death_and_respawn():
    inventory = [[0, "minecraft:stone", 5], [36, "minecraft:iron_boots", 1], [40, "minecraft:shield", 1]]
    actions = [
        *commands(2, "spawnpoint steve 3 -60 3", "xp add steve 30 levels"),
        *commands(4, "damage steve 100 fall"),
    ]
    actions += [
        packet(10, "client_command", b"\0"),
        *commands(15, "gamerule keep_inventory true", "give steve apple 3"),
    ]
    actions += [*commands(17, "damage steve 100 mob_attack by $zombie"), packet(24, "client_command", b"\0")]
    entities = [steve(client=True, game_mode="survival", inventory=inventory), mob("zombie", 12, 12)]
    return 35, actions, {"entities": entities, "player_state": True, "dimensions": True}


@situation
def gliding():
    actions = commands(1, "item replace entity steve armor.chest with elytra", "tp steve 8 -20 2 0 20")
    actions += [packet(4, "player_command", b"\0" + varint(6) + b"\0", target="steve")]
    actions += [used(tick, "firework_rocket", count=5) for tick in (8, 20)]
    return (
        60,
        actions,
        {
            "entities": [steve(client=True, game_mode="survival")],
            "player_state": True,
            "region": [[0, -61, 0], [15, 0, 31]],
        },
    )


@situation
def debug_stick():
    actions = commands(1, "op @a", "setblock 8 -60 10 oak_stairs", "setblock 9 -60 10 stone")
    actions += [
        {
            "tick": 3 + i,
            "op": "attack",
            "entity": "steve",
            "item": "minecraft:debug_stick",
            "pos": [8 + i % 2, -60, 10],
            "face": "north",
            "sneak": i > 4,
        }
        for i in range(6)
    ]
    actions += [used_on(10 + i, [8 + i // 6, -60, 10], "debug_stick", "north", sneak=i % 3 == 0) for i in range(7)]
    return 20, actions, {"entities": [steve(client=True, game_mode="creative")]}


@situation
def lodestone_compass():
    actions = [
        *commands(1, "setblock 8 -60 10 lodestone", "give steve compass 3"),
        used_on(3, [8, -60, 10], "compass", count=3),
        used_on(5, [8, -60, 10]),
    ]
    actions += [*commands(20, "setblock 8 -60 10 air"), *commands(30, "setblock 8 -60 10 lodestone")]
    return 50, actions, {"entities": [steve(client=True, game_mode="survival")], "player_state": True}


@situation
def bottles_at_water():
    actions = [
        *commands(1, "fill 6 -61 9 10 -61 13 water"),
        used(3, "glass_bottle", count=3),
        used(5, "glass_bottle"),
        used(7, "bucket"),
        used(9, "lily_pad"),
    ]
    actions += [
        *commands(20, "summon area_effect_cloud 8 -60 9 {Radius:3f,Duration:100,Tags:[breath]}"),
        used(22, "glass_bottle"),
    ]
    entities = [{**steve((8.5, -60, 7.5), game_mode="survival"), "rot": [0, 40]}]
    return 30, actions, {"entities": entities, "player_state": True}


@situation
def special_items():
    written = '{written_book_content:{title:"T",author:"A",pages:[{raw:{selector:"@p"}}]}}'
    actions = [
        used(3, "knowledge_book", components='{recipes:["minecraft:stick","minecraft:oak_planks"]}'),
        used(5, "written_book", components=written),
    ]
    actions += [
        used(7, "goat_horn"),
        used(9, "ender_eye"),
        used(11, "map"),
        used(13, "enchanted_book"),
        used(15, "bundle"),
        used(17, "firework_rocket"),
    ]
    actions += [used(19, "experience_bottle", count=3), used(21, "wind_charge"), used(23, "snowball")]
    entities = [{**steve(client=True, game_mode="survival"), "rot": [30, 60]}]
    return 60, actions, {"entities": entities, "player_state": True, "progress_state": True}


@situation
def eggs_and_pearls():
    actions = [used(3 + i, "egg", count=16) for i in range(40)]
    actions += [used(50, "ender_pearl"), used(70, "ender_pearl", count=2)]
    entities = [{**steve((8.5, -60, 5.5), game_mode="survival"), "rot": [0, 20]}]
    return 100, actions, {"entities": entities, "player_state": True}


@situation
def bunk_beds():
    beds = [
        f"setblock {x} {y} {z} red_bed[part={part},facing=south]"
        for x in (6, 10)
        for y in (-60, -59)
        for z, part in ((9, "foot"), (10, "head"))
    ]
    actions = [*commands(1, *beds), used_on(5, [6, -60, 9], face="up")]
    actions += [
        packet(40, "player_command", b"\0" + varint(0) + b"\0", target="steve"),
        used_on(50, [10, -60, 9], face="up"),
    ]
    actions += [
        *commands(80, "damage steve 1 generic"),
        used_on(110, [6, -59, 9], face="up"),
        *commands(150, "setblock 6 -59 10 air destroy"),
    ]
    more = {
        "time": 14000,
        "player_state": True,
        "entities": [steve((8.5, -60, 8.5), client=True, game_mode="survival")],
    }
    return 200, actions, more


@situation
def respawn_in_a_bed():
    die = lambda tick: [*commands(tick, "damage steve 1000 fall"), packet(tick + 25, "client_command", b"\0")]
    actions = [
        *commands(
            1, "setblock 8 -60 10 red_bed[part=foot,facing=south]", "setblock 8 -60 11 red_bed[part=head,facing=south]"
        )
    ]
    actions += [
        used_on(3, [8, -60, 10]),
        *commands(5, "give steve stick 9", "tp steve 14 -60 2"),
        *die(10),
        *commands(50, "setblock 8 -60 11 air"),
        *die(60),
    ]
    actions += [
        *commands(
            100,
            "gamerule keep_inventory true",
            "setblock 3 -60 3 respawn_anchor[charges=2]",
            "experience add steve 9 levels",
        ),
        *die(110),
    ]
    more = {
        "time": 14000,
        "player_state": True,
        "entities": [steve((8.5, -60, 8.5), client=True, game_mode="survival")],
        "dimensions": True,
    }
    return 160, actions, more


@situation
def respawn_anchors():
    lines = [
        "execute in the_nether run setblock 8 -60 10 respawn_anchor",
        "execute in the_nether run setblock 12 -60 10 red_bed[part=foot,facing=south]",
        "execute in the_nether run setblock 12 -60 11 red_bed[part=head,facing=south]",
        "execute in the_nether run tp steve 8.5 -60 8.5",
        "setblock 8 -60 10 respawn_anchor[charges=1]",
    ]
    actions = [
        *commands(1, *lines),
        *(used_on(10 + i, [8, -60, 10], "glowstone", "north") for i in range(3)),
        used_on(15, [8, -60, 10], face="north"),
    ]
    actions += [
        *commands(20, "damage steve 1000 fall"),
        packet(45, "client_command", b"\0"),
        *commands(60, "execute in the_nether run tp steve 12.5 -60 8.5"),
        used_on(70, [12, -60, 10], face="north"),
    ]
    actions += [
        *commands(90, "gamemode creative steve", "execute in overworld run tp steve 8.5 -60 8.5"),
        used_on(100, [8, -60, 10], face="north"),
    ]
    more = {
        "player_state": True,
        "entities": [steve((8.5, -60, 8.5), client=True, game_mode="survival")],
        "dimensions": True,
        "views": [{"dimension": "minecraft:the_nether", "region": [[0, -61, 0], [15, -50, 15]]}],
    }
    return 130, actions, more


@situation
def creative_breaks_blocks():
    places = [
        "bee_nest[honey_level=5]{bees:[{entity_data:{id:bee},ticks_in_hive:0,min_ticks_in_hive:600}]}",
        "shulker_box{Items:[{Slot:0b,id:stick,count:3}]}",
        "red_bed[part=foot,facing=south]",
        "ice",
        "oak_door[half=upper]",
        "sunflower[half=upper]",
        "decorated_pot",
        "chest{Items:[{Slot:0b,id:stick,count:3}]}",
        "spawner",
        "turtle_egg[eggs=3]",
    ]
    lines, actions = [], []
    for mode in range(2):
        z = 5 + mode * 7
        lines += [f"setblock {2 + i} -60 {z} {place}" for i, place in enumerate(places)]
        lines += [
            f"setblock 4 -60 {z + 1} red_bed[part=head,facing=south]",
            f"setblock 6 -61 {z} grass_block",
            f"setblock 6 -60 {z} oak_door[half=lower]",
            f"setblock 6 -59 {z} oak_door[half=upper]",
            f"setblock 7 -60 {z} sunflower[half=lower]",
            f"setblock 7 -59 {z} sunflower[half=upper]",
            f"setblock 13 -60 {z} sticky_piston[facing=up,extended=true]",
            f"setblock 13 -59 {z} piston_head[facing=up,type=sticky]",
        ]
        spots = [(2 + i, -59 if i in (4, 5) else -60) for i in range(len(places))] + [(13, -59)]
        actions += [
            {
                "tick": 5 + mode * 30 + i,
                "op": "attack",
                "entity": "steve",
                "pos": [x, y, z],
                "face": "up",
                "item": "minecraft:diamond_axe" if mode else "minecraft:stick",
            }
            for i, (x, y) in enumerate(spots)
        ]
        actions += [command(5 + mode * 30 + i, f"tp steve {x}.5 -60 {z + 2}.5") for i, (x, y) in enumerate(spots)]
    actions += commands(20, "gamemode survival steve", "effect give steve haste 100 255")
    actions.sort(key=lambda action: (action["tick"], action["op"] != "command"))
    more = {
        "entities": [steve((8.5, -60, 8.5), client=True, game_mode="creative")],
        "player_state": True,
        "block_entities": True,
    }
    return 70, [*commands(1, *lines), *actions], more


@situation
def fishing_for_mobs():
    cow = mob("cow", 8, 9, 7)
    actions = [used(tick, "fishing_rod", count=1) for tick in (2, 30, 40, 70)] + commands(
        65, "summon item 8 -60 9 {Item:{id:stick,count:1}}"
    )
    actions += [
        *commands(80, "tp $cow 2 -60 2"),
        used(90),
        used(130),
        used(140),
        *commands(150, "item replace entity steve weapon.mainhand with stick"),
    ]
    entities = [{**steve((8.5, -60, 5.5), game_mode="survival"), "rot": [0, 20]}, cow]
    return 160, actions, {"entities": entities, "player_state": True}


@situation
def adventure_mode():
    can = '{can_break:{blocks:"stone"},can_place_on:[{blocks:"#logs"},{blocks:"stone",state:{}}]}'
    actions = commands(
        1,
        "fill 6 -60 10 10 -60 10 stone",
        "setblock 8 -60 10 oak_log",
        "effect give steve haste 100 255",
        "gamemode adventure steve",
    )
    for i, (item, components) in enumerate(
        (("diamond_pickaxe", None), ("diamond_pickaxe", can), ("stone", None), ("stone", can), ("chest", can))
    ):
        more = {"components": components} if components else {}
        actions += [
            {
                "tick": 3 + i * 4 + j,
                "op": "attack",
                "entity": "steve",
                "item": f"minecraft:{item}",
                "pos": [6 + i + j, -60, 10],
                "face": "north",
                **more,
            }
            for j in range(2)
        ]
        actions += [used_on(5 + i * 4 + j, [7 + j, -60, 10], item, "north", **more) for j in range(2)]
    return 40, actions, {"entities": [steve(client=True, game_mode="survival")], "player_state": True}


@situation
def mending():
    items = ["iron_sword[damage=200,enchantments={mending:1}]", "bow"]
    lines = [
        "item replace entity steve armor.head with iron_helmet[damage=100,enchantments={mending:1}]",
        *(
            f"summon experience_orb 8 -60 9 {{Value:{value},Count:{count}}}"
            for value, count in ((3, 1), (37, 2), (149, 1))
        ),
    ]
    return (
        60,
        [*held(1, *items), *commands(1, *lines)],
        {"entities": [steve(client=True, game_mode="survival")], "player_state": True},
    )


@situation
def client_requests():
    box = (
        varint(0)
        + varint(1)
        + varint(0)
        + text("a:b")
        + bytes([0, 1, 0, 4, 4, 4])
        + varint(0)
        + varint(0)
        + text("")
        + le_float(1)
        + varint(0)
        + b"\0"
    )
    actions = [
        *commands(
            1,
            "op @a",
            "setblock 5 -60 5 structure_block",
            "setblock 7 -60 5 jigsaw",
            "setblock 9 -60 5 chest{Items:[{Slot:0b,id:stick,count:1}]}",
        )
    ]
    names = [
        ("chat_command", text("setblock 1 -60 1 stone")), ("client_information", text("de_de") + b"\2" + varint(0) + b"\1\x7f" + varint(0) + b"\0\1" + varint(0)),
        ("recipe_book_change_settings", varint(0) + b"\1\1"), ("recipe_book_seen_recipe", varint(3)), ("seen_advancements", varint(0) + text("minecraft:story/root")), ("seen_advancements", varint(1)),
        ("entity_tag_query", varint(1) + varint(1)), ("block_entity_tag_query", varint(2) + place(9, -60, 5)), ("player_abilities", b"\2"), ("player_action", varint(6) + place(0, 0, 0) + b"\0" + varint(1)),
        ("player_action", varint(4) + place(0, 0, 0) + b"\0" + varint(2)), ("player_action", varint(3) + place(0, 0, 0) + b"\0" + varint(3)), ("set_carried_item", b"\0\3"), ("client_command", varint(1)),
        ("set_structure_block", place(5, -60, 5) + box), ("jigsaw_generate", place(7, -60, 5) + varint(3) + b"\1"), ("change_game_mode", varint(0)), ("custom_payload", text("minecraft:brand") + text("x")),
    ]  # fmt: skip
    actions += [packet(3 + i, name, data) for i, (name, data) in enumerate(names)]
    inventory = [[0, "minecraft:stick", 9], [3, "minecraft:stone", 9]]
    return (
        40,
        actions,
        {
            "entities": [steve(client=True, game_mode="creative", inventory=inventory)],
            "player_state": True,
            "progress_state": True,
            "block_entities": True,
        },
    )


@situation
def maps():
    actions = [
        *commands(
            1,
            "fill 1 -61 11 5 -61 14 water",
            "setblock 9 -60 11 red_banner{CustomName:'x'}",
            "setblock 11 -60 11 white_banner",
        ),
        used(3, "map", count=1),
    ]
    actions += [
        used_on(10, [9, -60, 11]),
        used_on(12, [11, -60, 11]),
        used_on(14, [9, -60, 11]),
        used_on(16, [9, -60, 11]),
        *commands(
            20, "tp steve 70 -60 8", "item replace entity alex weapon.mainhand from entity steve weapon.mainhand"
        ),
    ]
    actions += [
        *commands(
            40, "tp steve 8 -60 8", "summon item_frame 3 -59 3 {Facing:3b}", "execute in the_nether run tp alex 8 6 8"
        ),
        *commands(60, "setblock 9 -60 11 air", "tp steve 300 -60 8"),
    ]
    actions += [
        *commands(80, "item replace entity steve armor.head with carved_pumpkin", "tp steve 8 -60 8", "tp alex 9 -60 9")
    ]
    entities = [steve(client=True, game_mode="survival"), alex((10.5, -60, 8.5), client=True, game_mode="survival")]
    return 110, actions, {"entities": entities, "player_state": True, "dimensions": True}


@situation
def food_and_hunger():
    actions = commands(1, "effect give steve hunger 1000 60", "gamerule natural_health_regeneration true")
    items = "bread suspicious_stew honey_bottle milk_bucket chorus_fruit golden_apple pufferfish ominous_bottle dried_kelp potion".split()
    for i, item in enumerate(items):
        actions += [used(100 + i * 50, item, count=2, food=3)]
    actions += commands(
        700, "difficulty hard", "effect clear steve", "effect give steve hunger 1000 255", "damage steve 9 generic"
    )
    return 1300, actions, {"entities": [steve(game_mode="survival")], "player_state": True}


@situation
def water_plants_and_air():
    lines = [
        "fill 1 -62 1 14 -56 14 water",
        "tp steve 4 -61 4",
        "effect give @e[type=cow] slowness 1000 9",
        "setblock 8 -62 8 bubble_column[drag=true]",
        "setblock 12 -62 12 sea_pickle[pickles=4]",
    ]
    lines += [
        f"summon {kind} {3 + i} -58 {5 + i}"
        for i, kind in enumerate(
            ("zombie", "skeleton", "iron_golem", "villager", "drowned", "guardian", "turtle", "axolotl")
        )
    ]
    more = {
        "entities": [steve((4.5, -60, 4.5), game_mode="survival"), mob("cow", 9, 4, 5)],
        "region": [[0, -63, 0], [15, -50, 15]],
        "player_state": True,
    }
    return (
        700,
        [
            *commands(1, *lines),
            *commands(400, "effect give steve water_breathing 9", "effect give steve conduit_power 9"),
        ],
        more,
    )
