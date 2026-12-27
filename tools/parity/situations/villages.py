"""Villages and raids."""

from generate import GROUND, command, steve

from .common import FENCE, WIDE, commands, hits, interacted, mob, situation

BEDS = [
    f"setblock {x} -60 {z} red_bed[facing=south,part={part}]"
    for x in (2, 4, 6)
    for z, part in ((2, "foot"), (3, "head"))
]


FARM = [
    "fill 8 -61 8 13 -61 13 farmland[moisture=7]", "setblock 10 -61 10 water", "fill 8 -60 8 13 -60 9 wheat[age=7]",
    "fill 8 -60 12 13 -60 13 carrots[age=7]", "fill 11 -60 10 13 -60 10 wheat[age=2]",
    "setblock 10 -60 10 composter[level=5]",
]  # fmt: skip


def village(time, ticks, *more_actions, **more):
    farmer = mob("villager", 9, 6, 2, "farmer")
    others = [mob("villager", 3 + i, 8, 3 + i, f"villager{i}") for i in range(3)]
    child = mob("villager", 6, 10, 9, "child", baby=True)
    build = commands(1, *BEDS, *FARM, "setblock 5 -60 12 bell", "setblock 2 -60 12 smoker")
    build += commands(
        2,
        "item replace entity $farmer mob.inventory.0 with wheat_seeds 20",
        "item replace entity $farmer mob.inventory.1 with bone_meal 9",
    )
    build += commands(2, "setblock 13 -60 4 barrel", "item replace entity $farmer mob.inventory.2 with wheat 60")
    entities = [*more.pop("entities", []), farmer, *others, child, mob("villager", 7, 11, 10, "child2", baby=True)]
    more = {"setup": [*GROUND, *FENCE], "time": time, "rules": {"advance_time": "true"}, "entities": entities, **more}
    return ticks, [*build, *more_actions], {**more, "block_entities": True}


@situation
def village_at_work():
    return village(2200, 1400)


@situation
def village_at_the_bell():
    return village(8900, 900)


@situation
def village_asleep():
    return village(11900, 900, *commands(600, "time set 23900"))


@situation
def villagers_breed():
    places = [(x, z, part) for x in (2, 4, 6) for z, part in ((3, "foot"), (4, "head"))]
    beds = [f"setblock {x} -60 {z} red_bed[facing=south,part={part}]" for x, z, part in places]
    actions = commands(1, "fill 1 -60 2 7 -59 10 stone hollow", "fill 2 -60 3 6 -59 9 air", *beds)
    actions += commands(5, *(f"item replace entity $villager{i} mob.inventory.0 with bread 12" for i in range(2)))
    villagers = [mob("villager", 3 + 2 * i, 7, 3 + i, f"villager{i}") for i in range(2)]
    return 1200, actions, {"entities": villagers, "time": 100, "rules": {"advance_time": "true"}}


@situation
def village_thanks_a_hero():
    hero = commands(3, "effect give steve hero_of_the_village 1000 2")
    return village(4000, 900, *hero, entities=[steve((7.5, -60, 7.5))])


@situation
def village_panics():
    attack = commands(200, "summon zombie 13 -60 2 {PersistenceRequired:1b}", "summon pillager 2 -60 13")
    return village(4000, 700, *attack, *commands(500, "kill @e[type=zombie]"))


@situation
def doors():
    door = lambda x, half: f"setblock {x} {-60 if half == 'lower' else -59} 7 oak_door[half={half}]"
    lines = ["fill 0 -60 7 15 -60 7 oak_fence", *(door(x, half) for x in (4, 10) for half in ("lower", "upper"))]
    lines += [
        "summon zombie 10 -60 3 {CanBreakDoors:1b,PersistenceRequired:1b}",
        "summon vindicator 4 -60 3 {CustomName:Johnny}",
    ]
    lines += ["setblock 4 -60 12 composter", "difficulty hard"]
    villagers = [mob("villager", 10, 12, 3), mob("villager", 4, 3, 4, "worker")]
    return (
        700,
        commands(1, *lines),
        {"setup": [*GROUND, *FENCE], "time": 3000, "difficulty": "hard", "entities": villagers},
    )


RAID = [
    "setblock 2 -60 0 bell",
    "setblock 4 -60 4 red_bed[part=foot,facing=south]", "setblock 4 -60 5 red_bed[part=head,facing=south]",
    "setblock 6 -60 4 red_bed[part=foot,facing=south]", "setblock 6 -60 5 red_bed[part=head,facing=south]",
    "setblock -3 -60 3 fletching_table",
]  # fmt: skip


def raid(ticks, *more_actions):
    actions = [*commands(1, *RAID), *commands(2, "effect give steve bad_omen 100 1")]
    actions += [*commands(100, "effect clear steve raid_omen", "effect give steve raid_omen 1 1"), *more_actions]
    region = [[-48, -61, -48], [48, -57, 48]]
    return (
        ticks,
        actions,
        {
            "entities": [steve((1.5, -60, 1.5)), mob("villager", 3, 2, 5)],
            "region": region,
            "dimensions": True,
            "time": 6000,
        },
    )


@situation
def raid_won():
    return raid(3300, *(command(tick, "kill @e[type=#raiders]") for tick in range(500, 3300, 100)))


@situation
def raid_lost():
    return raid(1500, *commands(700, "kill @e[type=villager]"))


@situation
def zombies_enter_a_village():
    lines = [*BEDS, "setblock 5 -60 12 bell"]
    lines += [f"summon {kind} {x} -60 24" for x, kind in ((2, "zombie"), (6, "husk"), (10, "zombie_villager"))]
    villagers = [mob("villager", 4 + 4 * i, 6, 5 + i, f"villager{i}") for i in range(3)]
    more = {
        "setup": GROUND,
        "region": WIDE,
        "time": 15000,
        "difficulty": "hard",
        "entities": [steve((-14.5, -60, -14.5)), *villagers],
    }
    return 1200, commands(1, *lines), more


@situation
def wandering_trader():
    lines = [
        "summon wandering_trader 3 -60 3 {wander_target:[I;26,-60,26],DespawnDelay:600,equipment:{}}",
        "summon trader_llama 5 -60 3",
        "summon zombie 14 -60 3",
    ]
    lines += [
        "execute as @e[type=trader_llama] run data modify entity @s leash.UUID set from entity @e[type=wandering_trader,limit=1] UUID"
    ]
    more = {
        "region": WIDE,
        "setup": GROUND,
        "time": 11000,
        "rules": {"advance_time": "true"},
        "entities": [steve((14.5, -60, 14.5))],
    }
    return 1400, [*commands(1, *lines), *commands(1300, "kill @e[type=zombie]")], more


@situation
def village_under_siege():
    rules = {"advance_time": "true", "spawn_mobs": "true"}
    return village(17600, 900, rules=rules, entities=[steve((8.5, -60, 13.5))], world={"seed": 5}, region=WIDE)


@situation
def cats_and_golems_of_a_village():
    rules = {"advance_time": "true", "spawn_mobs": "true"}
    return village(
        1000,
        2600,
        rules=rules,
        entities=[steve((8.5, -60, 13.5), game_mode="creative")],
        region=WIDE,
        difficulty="peaceful",
    )


@situation
def gossip():
    villagers = [mob("villager", 4 + 2 * i, 8, 5 + i, f"villager{i}") for i in range(4)]
    lines = [
        "data merge entity $villager0 {Gossips:[{Type:major_negative,Value:90,Target:[I;1447120457,1,0,1]},{Type:trading,Value:20,Target:[I;1447120457,1,0,1]},{Type:minor_positive,Value:20,Target:[I;1,2,3,4]}]}",
        "setblock 8 -60 12 bell",
    ]
    actions = [
        *commands(1, *lines),
        *hits(20, "villager1"),
        *commands(40, "damage $villager2 1 player_attack by steve"),
        *commands(300, "summon zombie 14 -60 3"),
        *commands(500, "kill @e[type=zombie]"),
    ]
    actions += [interacted(600, "villager0"), *commands(700, "kill $villager3")]
    more = {
        "setup": [*GROUND, *FENCE],
        "time": 9500,
        "entities": [steve((8.5, -60, 6.5), game_mode="survival"), *villagers],
        "rules": {"advance_time": "true"},
    }
    return 1300, actions, more


@situation
def zombie_infects_villagers():
    lines = [
        "effect give @e[type=villager] slowness 1000 2",
        "summon zombie 4 -60 12",
        "summon zombie_villager 12 -60 12 {VillagerData:{profession:farmer,level:3,type:snow}}",
        "effect give @e[type=zombie_villager] weakness 1000",
    ]
    villagers = [mob("villager", 4 + 4 * i, 5, 5 + i, f"villager{i}", baby=i == 1) for i in range(3)]
    actions = [
        *commands(1, *lines),
        *commands(5, "execute as @e[type=zombie_villager] run data merge entity @s {ConversionTime:90}"),
    ]
    return 700, actions, {"setup": [*GROUND, *FENCE], "time": 18000, "difficulty": "hard", "entities": villagers}
