"""Dimensions, natural spawning and terrain."""

from generate import steve

from .common import add, commands, interacted, mob, packed, situation, used, used_on


def dragon(phase):
    lines = [
        f"execute in the_end run summon ender_dragon 0 80 10 {{DragonPhase:{phase}}}",
        "execute in the_end run tp steve 0.5 100 16.5",
    ]
    more = {
        "dimensions": True,
        "dimension": "minecraft:the_end",
        "end": "normal",
        "region": [[-24, 50, -24], [24, 110, 32]],
    }
    platform = {
        "op": "fill",
        "dimension": "minecraft:the_end",
        "from": [-2, 99, 14],
        "to": [2, 99, 18],
        "block": "minecraft:obsidian",
    }
    return (
        260,
        commands(2, *lines),
        {**more, "setup": [platform], "entities": [steve(client=True, game_mode="survival")]},
    )


for number in range(11):
    add(f"dragon_phase_{number}", *dragon(number))


def nether_portal(*first):
    frame = ["fill 4 -60 5 7 -56 5 obsidian", "fill 5 -59 5 6 -57 5 nether_portal[axis=x]"]
    actions = [*commands(1, *first, *frame), *commands(3, "summon pig 5.5 -59 5.5", "tp steve 6.5 -59 5.5")]
    views = [{"dimension": "minecraft:the_nether", "region": [[-20, 30, -20], [20, 100, 20]]}]
    return 160, actions, {"dimensions": True, "views": views, "entities": [steve(client=True, game_mode="survival")]}


add("portals", *nether_portal())
add("portals_closed_by_rule", *nether_portal("gamerule allow_entering_nether_using_portals false"))


@situation
def end_gateway():
    lines = [
        "execute in the_end run setblock 0 75 20 end_gateway{Age:300L}",
        "execute in the_end run tp steve 0.5 75 20.5",
    ]
    more = {
        "dimensions": True,
        "dimension": "minecraft:the_end",
        "end": "normal",
        "region": [[-16, 60, 0], [16, 90, 32]],
    }
    return (
        80,
        commands(2, *lines),
        {**more, "entities": [steve(client=True, game_mode="survival")], "player_state": True},
    )


@situation
def spawn_eggs():
    cow = mob("cow", 5, 5, 5)
    actions = commands(
        1,
        "setblock 8 -60 10 spawner",
        "setblock 10 -60 10 trial_spawner",
        "setblock 12 -60 10 short_grass",
        "setblock 4 -61 12 water",
    )
    actions += [
        used_on(3, [8, -60, 10], "zombie_spawn_egg"),
        used_on(4, [10, -60, 10], "zombie_spawn_egg"),
        used_on(5, [12, -60, 10], "pig_spawn_egg"),
    ]
    actions += [
        used_on(6, [8, -61, 8], "sheep_spawn_egg"),
        used_on(7, [8, -60, 10], "cow_spawn_egg", "north"),
        interacted(8, "cow", "cow_spawn_egg"),
    ]
    actions += [interacted(9, "cow", "pig_spawn_egg"), used(10, "axolotl_spawn_egg")]
    more = {
        "entities": [{**steve((4.5, -60, 10.5), game_mode="survival"), "rot": [0, 60]}, cow],
        "block_entities": True,
    }
    return 30, actions, {**more, "player_state": True}


@situation
def world_border():
    actions = [
        *commands(
            1,
            "worldborder center 8 8",
            "worldborder set 12",
            "worldborder damage buffer 1",
            "worldborder damage amount 2",
        ),
        *commands(5, "worldborder set 6 3s", "worldborder warning distance 5"),
    ]
    actions += [
        *commands(20, "worldborder get", "worldborder add 4 2s"),
        *commands(80, "worldborder add -8 2s", "tp steve 1 -60 1"),
        *commands(160, "worldborder set 60000000", "worldborder get"),
    ]
    more = {
        "entities": [steve(client=True, game_mode="survival"), mob("cow", 9, 9, 5)],
        "player_state": True,
        "feedback": True,
    }
    return 180, actions, more


@situation
def dragon_comes_back():
    end = "execute in the_end positioned"
    actions = [
        *commands(2, "execute in the_end run tp steve 0.5 100 16.5"),
        *commands(60, "execute in the_end run kill @e[type=ender_dragon]"),
    ]
    crystals = [
        f"{end} {x} 0 {z} positioned over motion_blocking run summon end_crystal ~ ~ ~"
        for x, z in ((3.5, 0.5), (-2.5, 0.5), (0.5, 3.5))
    ]
    actions += [
        *commands(
            330,
            *crystals,
            f"{end} 0.5 0 -2.5 positioned over motion_blocking run tp steve ~ ~ ~",
            "execute at steve run tp steve ~ ~1 ~-3",
        )
    ]
    actions += [used_on(335, [0, 62, -3], "end_crystal")]
    more = {
        "dimensions": True,
        "dimension": "minecraft:the_end",
        "end": "normal",
        "region": [[-24, 50, -24], [24, 110, 32]],
    }
    platform = {
        "op": "fill",
        "dimension": "minecraft:the_end",
        "from": [-2, 99, 14],
        "to": [2, 99, 18],
        "block": "minecraft:obsidian",
    }
    return 1000, actions, {**more, "setup": [platform], "entities": [steve(client=True, game_mode="creative")]}


@situation
def patrol_spawns():
    more = {
        "world": {"seed": 0},
        "rules": {"spawn_mobs": "true", "spawn_patrols": "true"},
        "time": 145000,
        "difficulty": "hard",
        "dimensions": True,
    }
    more |= {
        "view_distance": 5,
        "fresh_spawners": True,
        "region": [[-64, -61, -64], [80, -50, 80]],
        "entities": [steve(game_mode="survival")],
    }
    return 30, [], more


@situation
def natural_spawning():
    more = {
        "rules": {"spawn_mobs": "true", "mob_griefing": "true"},
        "time": 18000,
        "difficulty": "hard",
        "dimensions": True,
        "view_distance": 5,
    }
    more |= {"region": [[-64, -61, -64], [80, -50, 80]], "entities": [steve((8.5, -60, 8.5), game_mode="creative")]}
    return (
        400,
        commands(
            1,
            "fill -40 -61 -40 -20 -59 -20 water",
            "fill 30 -61 30 40 -60 40 stone",
            "effect give steve invisibility 1000",
        ),
        more,
    )


@situation
def animals_spawn():
    more = {
        "rules": {"spawn_mobs": "true"},
        "time": 1000,
        "dimensions": True,
        "view_distance": 5,
        "region": [[-64, -61, -64], [80, -50, 80]],
    }
    return 820, [], {**more, "entities": [steve((8.5, -60, 8.5), game_mode="creative")]}


@situation
def nether_life_spawns():
    more = {
        "rules": {"spawn_mobs": "true"},
        "time": 1000,
        "dimensions": True,
        "view_distance": 4,
        "dimension": "minecraft:the_nether",
        "region": [[-48, 0, -48], [64, 12, 64]],
    }
    return (
        500,
        commands(1, "execute in the_nether run tp steve 8.5 6 8.5"),
        {**more, "entities": [steve((8.5, -60, 8.5), game_mode="creative")]},
    )


def generated(name, low, high):
    return packed(
        commands(2, f"execute in parity:{name} run fill 0 {low} 0 1 {low} 1 gold_block"),
        5,
        dimension=f"parity:{name}",
        region=[[0, low, 0], [15, high, 15]],
        rules={"spawn_monsters": "false"},
        entities=[],
        setup=[],
    )


@situation
def terrain_of_every_density_function():
    return generated("every_function", 0, 31)


@situation
def debug_world():
    return generated("debug", 58, 72)
