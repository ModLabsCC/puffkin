"""Vehicles, mounts and other entities that players use."""

from generate import entity, packet, steve, varint

from .common import WIDE, commands, hits, interacted, mob, quick, situation, used, used_on


@situation
def armor_stands_and_frames():
    lines = [
        "summon armor_stand 6 -60 10 {ShowArms:1b}",
        "summon armor_stand 9 -60 10",
        "fill 3 -60 13 12 -58 13 stone",
    ]
    lines += ["summon item_frame 4 -59 12 {Facing:2b}", "summon glow_item_frame 6 -59 12 {Facing:2b,Item:{id:clock}}"]
    stands = [
        entity("stand", "armor_stand", [8.5, -60, 10.5], 5),
        entity("frame", "item_frame", [10.5, -58.5, 12.97], 6),
    ]
    items = "iron_helmet iron_chestplate iron_leggings iron_boots shield iron_sword name_tag stick".split()
    actions = commands(1, *lines) + [interacted(2 + i, "stand", item) for i, item in enumerate(items)]
    actions += [interacted(12 + i, "stand", sneak=bool(i % 2)) for i in range(4)] + [
        interacted(18, "frame", "filled_map")
    ]
    actions += [interacted(20 + i, "frame", "stick") for i in range(9)]
    actions += [used_on(31, [3 + i, -58, 13], "painting", "north") for i in range(4)]
    actions += [
        {"tick": 40 + i, "op": "attack_entity", "entity": "steve", "target": t}
        for i, t in enumerate(("frame", "stand", "stand"))
    ]
    return 50, actions, {"entities": [steve((8.5, -60, 9.5), game_mode="survival"), *stands], "player_state": True}


@situation
def leashes():
    mobs = [mob(kind, 5 + 2 * i, 9, 5 + i) for i, kind in enumerate(("cow", "pig", "happy_ghast"))]
    boat = entity("boat", "oak_boat", [11.5, -60, 9.5], 9)
    actions = commands(1, "setblock 8 -60 11 oak_fence", "setblock 3 -60 11 oak_fence")
    actions += [
        interacted(3 + i, name, "lead", count=4) for i, name in enumerate(("cow", "pig", "happy_ghast", "boat"))
    ]
    actions += [
        used_on(10, [8, -60, 11], "stick", "north"),
        *commands(40, "tp $cow 8 -60 25"),
        used_on(60, [8, -60, 11], "shears", "north"),
    ]
    actions += [
        interacted(70, "pig", "lead"),
        used_on(75, [3, -60, 11], "stick", "north"),
        *commands(90, "setblock 3 -60 11 air"),
    ]
    return 120, actions, {"entities": [steve(game_mode="survival"), *mobs, boat], "region": WIDE}


@situation
def mounts():
    kinds = "horse donkey camel strider pig happy_ghast nautilus skeleton_horse".split()
    entities = [mob(kind, 2 + i * 3 % 13, 6 + i // 5 * 4, 5 + i) for i, kind in enumerate(kinds)]
    actions = commands(
        1, "execute as @e[type=!player] run data merge entity @s {Tame:1b,equipment:{saddle:{id:saddle}}}"
    )
    for i, kind in enumerate(kinds):
        start = 5 + i * 20
        actions += [*commands(start, f"tp steve ${kind}"), interacted(start + 1, kind)]
        actions += [
            packet(start + 5, "player_input", b"\x11"),
            packet(start + 8, "player_command", b"\0" + varint(3) + varint(80), target="steve"),
        ]
        actions += [
            packet(start + 12, "player_command", b"\0" + varint(5) + b"\0", target="steve"),
            packet(start + 14, "container_close", b"\1"),
        ]
        rod = {"strider": "warped_fungus_on_a_stick", "pig": "carrot_on_a_stick"}.get(kind)
        actions += [used(start + 10, rod)] if rod else []
        actions += [packet(start + 16, "player_input", b"\x20"), packet(start + 18, "player_input", b"\0")]
    return (
        180,
        actions,
        {"entities": [steve(client=True, game_mode="survival"), *entities], "region": WIDE, "player_state": True},
    )


@situation
def interactions_and_markers():
    lines = [
        "summon marker 3 -60 3 {data:{a:1}}",
        "summon text_display 4 -58 4 {text:'hi',billboard:center}",
        "summon block_display 6 -58 4 {block_state:{Name:stone},start_interpolation:0,interpolation_duration:9}",
    ]
    lines += ["data merge entity $box {width:2f,height:2f,response:1b}"]
    actions = [
        *commands(1, *lines),
        *hits(3, "box"),
        interacted(5, "box", "stick"),
        *commands(
            7,
            "execute as $box on attacker run setblock 1 -60 1 stone",
            "execute as $box on target run setblock 2 -60 1 stone",
        ),
    ]
    actions += [
        *commands(
            9,
            "data merge entity $box {response:0b}",
            "execute as @e[type=block_display] run data merge entity @s {transformation:{translation:[1f,0f,0f]}}",
        ),
        *hits(11, "box"),
        interacted(12, "box"),
    ]
    return (
        30,
        actions,
        {
            "entities": [steve(client=True, game_mode="survival"), mob("interaction", 8, 10, 9, "box")],
            "player_state": True,
            "feedback": True,
        },
    )


def railway(kind="minecart"):
    rail = lambda x, y, z, shape, kind="rail": f"setblock {x} {y} {z} {kind}[shape={shape}]"
    lines = [
        "fill 1 -61 1 14 -61 1 redstone_block",
        "fill 5 -60 1 8 -60 1 stone",
        "fill 1 -61 13 7 -61 13 redstone_block",
    ]
    lines += [
        rail(1, -60, 1, "south_east"),
        rail(2, -60, 1, "east_west", "powered_rail"),
        rail(3, -60, 1, "east_west", "powered_rail"),
        rail(4, -60, 1, "ascending_east", "powered_rail"),
    ]
    lines += [
        rail(x, -59, 1, "east_west", kind)
        for x, kind in ((5, "rail"), (6, "detector_rail"), (7, "activator_rail"), (8, "rail"))
    ]
    lines += [
        rail(9, -60, 1, "ascending_west"),
        rail(14, -60, 1, "south_west"),
        *(rail(x, -60, 1, "east_west") for x in range(10, 14)),
    ]
    lines += [rail(14, -60, z, "north_south") for z in range(2, 13)] + [
        rail(14, -60, 13, "north_west"),
        rail(1, -60, 13, "north_east"),
    ]
    lines += [rail(x, -60, 13, "east_west", "powered_rail" if x in (6, 11) else "rail") for x in range(2, 14)] + [
        rail(1, -60, z, "north_south") for z in range(2, 13)
    ]
    return lines + ["setblock 11 -61 13 stone", "setblock 6 -58 2 comparator[facing=south]"]


@situation
def minecarts_go_round():
    kinds = "minecart chest_minecart hopper_minecart furnace_minecart tnt_minecart command_block_minecart".split()
    carts = [
        entity(
            kind,
            kind,
            [2.5 if i < 3 else 1.5, -60, 1.5 if i < 3 else 3.5 + 2 * i],
            5 + i,
            motion=[0.2, 0, 0] if i < 3 else [0, 0, -0.3],
        )
        for i, kind in enumerate(kinds)
    ]
    actions = [
        *commands(
            1,
            *railway(),
            "data merge entity $command_block_minecart {Command:'setblock 8 -60 8 gold_block'}",
            "summon item 6 -58 1 {Item:{id:stick,count:9}}",
        )
    ]
    actions += [
        *commands(5, "tp steve 3 -60 9"),
        interacted(6, "furnace_minecart", "coal", count=9),
        interacted(8, "minecart"),
        packet(30, "player_input", b"\x01"),
    ]
    actions += [
        packet(60, "player_input", b"\x20"),
        *commands(80, "tp steve 8.5 -60 8.5"),
        *hits(90, "chest_minecart"),
        *commands(200, "damage $tnt_minecart 9 arrow", "summon cow 7 -60 13"),
    ]
    return (
        260,
        actions,
        {"entities": [steve((3.5, -60, 9.5), client=True, game_mode="survival"), *carts], "block_entities": True},
    )


@situation
def boats_with_chests():
    boat = entity("boat", "oak_chest_boat", [8.5, -60, 10.5], 9)
    raft = entity("raft", "bamboo_raft", [5.5, -60, 10.5], 10)
    actions = [
        *commands(1, "fill 1 -61 9 14 -61 14 water", "item replace entity $boat container.0 with stick 9"),
        interacted(3, "boat", sneak=True),
    ]
    actions += [
        *quick(5, 0, 60),
        packet(8, "container_close", b"\1"),
        interacted(10, "boat"),
        packet(12, "player_input", b"\x01"),
        packet(14, "paddle_boat", b"\1\1"),
    ]
    actions += [
        packet(30, "player_input", b"\x20"),
        packet(32, "player_input", b"\0"),
        interacted(40, "raft"),
        *commands(
            50,
            "ride steve dismount",
            "fill 1 -62 9 14 -62 14 soul_sand",
            "fill 1 -61 9 14 -61 14 bubble_column[drag=false]",
        ),
    ]
    actions += [*commands(100, "fill 1 -62 9 14 -62 14 magma_block", "summon pig 5 -60 10")] + [
        hit for i in range(6) for hit in hits(160 + i, "boat")
    ]
    return (
        200,
        actions,
        {
            "entities": [steve(client=True, game_mode="survival"), boat, raft],
            "player_state": True,
            "region": [[0, -63, 0], [15, -50, 15]],
        },
    )


@situation
def cushions():
    lines = [
        "setblock 6 -60 10 oak_slab",
        "setblock 8 -60 10 white_carpet",
        "setblock 10 -60 10 oak_stairs",
        "setblock 12 -60 10 cauldron",
        "setblock 4 -60 10 red_bed[part=foot,facing=south]",
    ]
    actions = [
        *commands(1, *lines),
        *(used_on(3 + i, [2 + 2 * i, -60 if i else -61, 10], "red_cushion") for i in range(6)),
    ]
    actions += [
        interacted(12, "cushion"),
        interacted(14, "cushion"),
        packet(20, "player_input", b"\x20"),
        *hits(25, "cushion"),
    ]
    actions += commands(30, "setblock 6 -59 10 water", "setblock 8 -61 10 air")
    return (
        80,
        actions,
        {
            "entities": [steve((8.5, -60, 7.5), client=True, game_mode="survival"), mob("cushion", 8, 5, 9)],
            "player_state": True,
        },
    )


@situation
def happy_ghast_ride():
    actions = [
        *commands(
            1, "data merge entity $happy_ghast {equipment:{body:{id:white_harness}}}", "ride steve mount $happy_ghast"
        )
    ]
    actions += [
        packet(5, "player_input", b"\x01"),
        packet(20, "player_input", b"\x15"),
        packet(40, "player_input", b"\x0a"),
        packet(60, "player_input", b"\x20"),
    ]
    actions += [*hits(70, "happy_ghast"), interacted(75, "happy_ghast", "shears", sneak=True)]
    more = {
        "entities": [steve(client=True, game_mode="survival"), mob("happy_ghast", 8, 11, 9)],
        "region": WIDE,
        "player_state": True,
    }
    return 120, actions, more
