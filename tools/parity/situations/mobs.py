"""Mobs among each other and with players."""

from generate import GROUND, command, entity, packet, steve, varint

from .common import FENCE, WIDE, commands, hits, interacted, mob, situation, used_on


@situation
def parrots_on_shoulders():
    parrots = [entity(f"parrot{i}", "parrot", [8.5, -60, 9.5], 4 + i) for i in range(2)]
    actions = [interacted(2 + i, f"parrot{i % 2}", "wheat_seeds", count=9) for i in range(40)]
    actions += commands(120, "tp $parrot0 steve", "tp $parrot1 steve") + commands(
        122, "execute as steve at @s run tp @s ~ ~ ~0.2"
    )
    actions += commands(150, "damage steve 1 generic") + commands(170, "tp $parrot0 steve", "gamemode spectator steve")
    return 190, actions, {"entities": [steve(client=True, game_mode="survival"), *parrots], "player_state": True}


def alone(kind, ticks, *lines, count=3, **more):
    mobs = [mob(kind, 4 + 3 * i, 7, 20 + i, f"{kind}{i}") for i in range(count)]
    entities = [*more.pop("entities", []), *mobs]
    return ticks, commands(1, *lines), {"setup": [*GROUND, *FENCE], "entities": entities, **more}


@situation
def bees_and_crops():
    crops = ["fill 9 -61 2 13 -61 6 farmland", "fill 9 -60 2 13 -60 6 wheat[age=1]", "setblock 4 -60 4 poppy"]
    bees = ",".join(
        f"{{entity_data:{{id:bee,HasNectar:1b}},min_ticks_in_hive:{ticks},ticks_in_hive:0}}" for ticks in (300, 500)
    )
    crops.append(f"setblock 3 -60 12 beehive{{bees:[{bees}]}}")
    return alone("bee", 1600, *crops, "fill 5 -60 12 7 -60 12 dandelion", time=3000, block_entities=True)


@situation
def cat_brings_a_gift():
    actions = [interacted(2 + i, "cat0", "cod", count=9) for i in range(12)]
    bed = commands(
        1, "setblock 8 -60 10 red_bed[facing=south,part=foot]", "setblock 8 -60 11 red_bed[facing=south,part=head]"
    )
    actions += [
        *bed,
        *commands(30, "data merge entity $cat0 {Sitting:0b}"),
        used_on(40, [8, -60, 10]),
        command(400, "summon creeper 8 -60 6"),
    ]
    cats = [mob("cat", 8, 9, 5, "cat0")]
    rules = {"advance_time": "true"}
    return (
        700,
        actions,
        {"entities": [steve(game_mode="survival"), *cats], "time": 13000, "rules": rules, "setup": [*GROUND, *FENCE]},
    )


@situation
def pandas():
    genes = ["lazy", "worried", "playful", "weak", "aggressive", "brown"]
    lines = [
        f'summon panda {2 + 2 * i} -60 5 {{MainGene:"{gene}",HiddenGene:"{gene}"}}' for i, gene in enumerate(genes)
    ]
    lines += [
        f"summon panda {4 + i} -60 10 {{Age:-9000,MainGene:{gene},HiddenGene:{gene}}}"
        for i, gene in enumerate(("weak", "weak", "weak", "playful"))
    ]
    lines += ["summon item 5 -60 9 {Item:{id:bamboo,count:9}}", "fill 2 -60 12 13 -60 12 bamboo"]
    return 900, commands(1, *lines), {"setup": [*GROUND, *FENCE], "entities": [steve((8.5, -60, 7.5))]}


@situation
def pandas_fed():
    lines = ["fill 2 -60 12 13 -57 12 bamboo", "fill 2 -60 3 13 -57 3 bamboo"]
    feed = [interacted(5 + i, f"panda{i % 2}", "bamboo", count=9) for i in range(4)]
    pandas = [mob("panda", 7 + i, 10, 6 + i, f"panda{i}") for i in range(2)]
    return 400, [*commands(1, *lines), *feed], {"setup": [*GROUND, *FENCE], "entities": [steve(), *pandas]}


@situation
def turtles_lay_eggs():
    beach = ["fill 1 -61 1 14 -61 6 sand", "fill 1 -62 8 14 -61 14 water"]
    feed = [interacted(3 + i, f"turtle{i}", "seagrass") for i in range(2)]
    turtles = [mob("turtle", 7 + i, 5, 6 + i, f"turtle{i}") for i in range(2)]
    more = {
        "setup": [*GROUND, *FENCE],
        "entities": [steve((8.5, -60, 4.5)), *turtles],
        "region": [[0, -63, 0], [15, -50, 15]],
    }
    return 1500, [*commands(1, *beach), *feed], more


@situation
def zombies_and_turtle_eggs():
    return alone("zombie", 900, "setblock 8 -60 12 turtle_egg[eggs=3]", count=1, time=18000, difficulty="hard")


@situation
def dolphins_play():
    lines = ["fill 1 -62 1 14 -56 14 water", "summon item 8 -58 8 {Item:{id:stick,count:1},PickupDelay:0s}"]
    actions = [*commands(1, *lines), interacted(10, "dolphin0", "cod")]
    dolphins = [entity(f"dolphin{i}", "dolphin", [6.5 + i, -58, 8.5], 8 + i) for i in range(2)]
    more = {"entities": [steve((8.5, -58, 6.5)), *dolphins], "region": [[0, -63, 0], [15, -50, 15]], "setup": GROUND}
    return 700, actions, more


@situation
def foxes_by_day():
    lines = ["setblock 3 -60 12 sweet_berry_bush[age=3]", "summon rabbit 11 -60 11", "summon chicken 12 -60 3"]
    lines += ["summon item 6 -60 9 {Item:{id:apple,count:2}}", "fill 7 -57 2 13 -57 6 stone"]
    return alone("fox", 900, *lines, time=6000)


@situation
def foxes_by_night():
    lines = [
        "setblock 3 -60 12 sweet_berry_bush[age=3]",
        "summon rabbit 11 -60 11",
        "summon chicken 12 -60 3",
        "summon cod 8 -60 12",
    ]
    return alone("fox", 900, *lines, time=18000)


@situation
def rabbits_raid_a_garden():
    lines = ["fill 5 -61 9 11 -61 12 farmland", "fill 5 -60 9 11 -60 12 carrots[age=7]", "summon wolf 2 -60 2"]
    lines += [f"summon rabbit {4 + i} -60 4 {{RabbitType:{kind}}}" for i, kind in enumerate((0, 1, 2, 3, 4, 5, 99))]
    return (
        700,
        commands(1, *lines),
        {"setup": [*GROUND, *FENCE], "entities": [steve((13.5, -60, 13.5), game_mode="survival")]},
    )


@situation
def sniffers_dig():
    return alone("sniffer", 1200, "fill -16 -61 -16 31 -61 31 moss_block", count=2, setup=GROUND, region=WIDE)


@situation
def endermen_carry_blocks():
    lines = [
        f'summon enderman {4 + i * 4} -60 5 {{carriedBlockState:{{Name:"minecraft:{b}"}}}}'
        for i, b in enumerate(("dirt", "tnt"))
    ]
    lines += ["fill 2 -60 10 13 -60 12 poppy", "summon endermite 8 -60 8"]
    actions = [*commands(1, *lines), *commands(400, "weather rain"), *commands(500, "summon arrow 4 -58 5")]
    rules = {"mob_griefing": "true"}
    return (
        700,
        actions,
        {
            "setup": [*GROUND, *FENCE],
            "time": 18000,
            "rules": rules,
            "entities": [steve((8.5, -60, 13.5), game_mode="survival")],
        },
    )


@situation
def piglins_and_hoglins():
    lines = [f"summon piglin {2 + i * 3} -60 4 {{IsImmuneToZombification:1b,CannotHunt:0b}}" for i in range(4)]
    lines += [
        "summon hoglin 8 -60 11 {IsImmuneToZombification:1b}",
        "summon item 7 -60 7 {Item:{id:gold_ingot,count:3}}",
    ]
    lines += ["summon item 4 -60 7 {Item:{id:golden_helmet,count:1}}", "setblock 13 -60 12 soul_torch"]
    actions = [*commands(1, *lines), *commands(500, "summon zombified_piglin 8 -60 8")]
    return 900, actions, {"setup": [*GROUND, *FENCE], "entities": [steve((13.5, -60, 2.5), game_mode="survival")]}


@situation
def piglin_barter():
    piglins = [mob("piglin", 6 + 2 * i, 10, 5 + i, f"piglin{i}") for i in range(3)]
    actions = commands(
        1,
        "execute as @e[type=piglin] run data merge entity @s {IsImmuneToZombification:1b}",
        "item replace entity steve armor.head with golden_helmet",
    )
    actions += [interacted(10 + 130 * i + j, f"piglin{j}", "gold_ingot") for i in range(3) for j in range(3)]
    return 420, actions, {"setup": [*GROUND, *FENCE], "entities": [steve(game_mode="survival"), *piglins]}


@situation
def copper_golems_sort():
    lines = ["setblock 3 -60 3 copper_chest{Items:[{Slot:0b,id:stone,count:40},{Slot:1b,id:dirt,count:9}]}"]
    lines += [
        "setblock 12 -60 3 chest{Items:[{Slot:0b,id:dirt,count:1}]}",
        "setblock 12 -60 12 chest",
        "setblock 3 -60 12 trapped_chest",
    ]
    return alone("copper_golem", 1200, *lines, count=2, block_entities=True)


@situation
def llama_caravan():
    llamas = [mob("llama", 5 + i, 6, 6 + i, f"llama{i}") for i in range(4)]
    actions = [
        command(1, "execute as @e[type=llama] run data merge entity @s {Tame:1b}"),
        interacted(3, "llama0", "lead"),
    ]
    actions += [command(20 + i, f"tp steve 8.5 -60 {8 + i * 0.2:.1f}") for i in range(80)]
    return 160, actions, {"region": WIDE, "entities": [steve(), *llamas]}


@situation
def mobs_turn_into_others():
    lines = [
        "fill 1 -62 1 6 -58 6 water",
        "summon zombie 3 -61 3 {DrownedConversionTime:40}",
        "summon husk 4 -61 4 {DrownedConversionTime:40}",
    ]
    lines += ["summon hoglin 10 -60 4 {TimeInOverworld:200}", "summon piglin 12 -60 4 {TimeInOverworld:200}"]
    lines += [
        "summon skeleton 10 -60 11 {StrayConversionTime:40}",
        "setblock 10 -60 11 powder_snow",
        "setblock 10 -59 11 powder_snow",
    ]
    lines += [
        "summon zombie_villager 13 -60 11 {ConversionTime:60,PersistenceRequired:1b}",
        "summon tadpole 2 -60 2 {Age:23950}",
    ]
    struck = {"mooshroom": (13, 8), "pig": (13, 13), "creeper": (8, 13), "villager": (8, 9)}
    lines += [f"summon {kind} {x} -60 {z} {{NoAI:1b}}" for kind, (x, z) in struck.items()]
    actions = commands(1, *lines) + commands(150, *(f"summon lightning_bolt {x} -60 {z}" for x, z in struck.values()))
    return 320, actions, {"region": [[0, -63, 0], [15, -50, 15]], "time": 18000}


STEVES = "[I;1447120457,1,0,1]"


@situation
def mooshrooms():
    cows = [mob("mooshroom", 3 + 3 * i, 8, 5 + i, f"mooshroom{i}") for i in range(4)]
    actions = commands(1, "data merge entity $mooshroom1 {Type:brown}", "data merge entity $mooshroom2 {Type:brown}")
    used_items = [(0, "bowl"), (1, "blue_orchid"), (1, "poppy"), (1, "bowl"), (1, "bowl"), (0, "shears"), (1, "shears")]
    actions += [interacted(3 + i, f"mooshroom{cow}", item) for i, (cow, item) in enumerate(used_items)]
    actions += commands(12, "execute at $mooshroom2 run summon lightning_bolt")
    return 40, actions, {"entities": [steve((7.5, -60, 6.5), game_mode="survival"), *cows], "player_state": True}


@situation
def patrol():
    lines = ["summon pillager 2 -60 2 {Patrolling:1b,PatrolLeader:1b,patrol_target:[I;28,-60,28]}"]
    lines += [f"summon {kind} {x} -60 4 {{Patrolling:1b}}" for x, kind in ((2, "pillager"), (5, "vindicator"))]
    lines += [f"summon pillager {x} -60 1 {{Patrolling:1b,patrol_target:[I;-14,-60,20]}}" for x in (5, 9)]
    return 500, commands(1, *lines), {"setup": GROUND, "region": WIDE, "entities": [steve((-14.5, -60, -14.5))]}


@situation
def patrol_leader_dies():
    lines = ["summon pillager 8 -60 8 {Patrolling:1b,PatrolLeader:1b,patrol_target:[I;8,-60,9]}"]
    lines += [f"summon {kind} {x} -60 4" for x, kind in ((4, "pillager"), (7, "vindicator"), (12, "witch"))]
    lines[0] = "execute as @e[limit=1,type=pig] at @s run " + lines[0]
    banner = "item replace entity @e[type=pillager,limit=1,sort=nearest,x=8,z=8] armor.head with white_banner"
    kills = "damage @e[type=pillager,limit=1,sort=nearest,x=8,y=-60,z=8] 100 player_attack by steve"
    actions = [*commands(1, *lines, banner), *commands(10, kills)]
    return 100, actions, {"entities": [steve(game_mode="survival"), mob("pig", 14, 14, 9)]}


@situation
def ocelot_hunts():
    return alone("ocelot", 400, "summon chicken 12 -60 11", "summon turtle 3 -60 12 {Age:-20000}", count=1)


@situation
def goats_ram():
    goats = [mob("goat", 3 + i * 5, 3, 4 + i, f"goat{i}") for i in range(3)]
    lines = ["fill 1 -60 9 14 -58 9 oak_log", "data merge entity $goat2 {IsScreamingGoat:1b}"]
    lines += [f"summon pig {3 + i * 5} -60 8 {{NoAI:1b,Invulnerable:1b,PersistenceRequired:1b}}" for i in range(3)]
    lines += ["fill 5 -60 1 5 -58 8 glass", "fill 10 -60 1 10 -58 8 glass"]
    actions = [
        command(tick, f"execute as @e[type=pig] at @s run tp @s ~ ~{up} ~")
        for start in range(60, 1500, 60)
        for tick, up in ((start, 6), (start + 25, -6))
    ]
    return 1500, [*commands(1, *lines), *actions], {"setup": [*GROUND, *FENCE], "entities": goats}


@situation
def evoker_and_sheep():
    lines = [f"summon sheep {x} -60 12 {{Color:11b,NoAI:1b}}" for x in (4, 8, 12)]
    lines += ["summon evoker 8 -60 8"]
    fight = commands(300, "summon iron_golem 8 -60 2")
    return 700, [*commands(1, *lines), *fight], {"setup": [*GROUND, *FENCE], "rules": {"mob_griefing": "true"}}


@situation
def allay_brings_items():
    allay = mob("allay", 8, 8, 5)
    actions = [
        *commands(1, "setblock 12 -60 12 note_block", "setblock 3 -60 12 jukebox"),
        interacted(3, "allay", "stick"),
    ]
    actions += commands(
        10, *(f"summon item {x} -60 {z} {{Item:{{id:stick,count:2}}}}" for x, z in ((3, 5), (12, 8), (5, 11)))
    )
    actions += [used_on(tick, [12, -60, 12], face="north") for tick in (150, 160)]
    actions += [interacted(300, "allay")]
    actions += [
        used_on(320, [3, -60, 12], "music_disc_cat"),
        *(interacted(tick, "allay", "amethyst_shard") for tick in (380, 385)),
    ]
    entities = [steve((8.5, -60, 6.5), client=True, game_mode="survival"), allay]
    return 420, actions, {"setup": [*GROUND, *FENCE], "entities": entities, "player_state": True}


@situation
def copper_golems_wax():
    golems = [mob("copper_golem", 4 + 4 * i, 8, 5 + i, f"golem{i}") for i in range(3)]
    states = ("unaffected", "exposed", "oxidized")
    actions = commands(1, *(f"data merge entity $golem{i} {{weather_state:{state}}}" for i, state in enumerate(states)))
    actions += commands(
        1, "item replace entity $golem0 weapon.mainhand with apple", "data merge entity $golem2 {next_weather_age:5L}"
    )
    actions += commands(
        1, "item replace entity $golem1 saddle with poppy", "item replace entity $golem1 armor.head with poppy"
    )
    order = [
        (0, None),
        (0, "honeycomb"),
        (0, "iron_axe"),
        (1, "iron_axe"),
        (1, "shears"),
        (2, "honeycomb"),
        (2, "iron_axe"),
    ]
    actions += [interacted(3 + i, f"golem{golem}", item) for i, (golem, item) in enumerate(order)]
    actions += commands(15, "execute at $golem1 run summon lightning_bolt")
    more = {"setup": [*GROUND, *FENCE], "entities": [steve((8.5, -60, 6.5), game_mode="survival"), *golems]}
    return 400, actions, {**more, "player_state": True}


@situation
def sulfur_cubes():
    cubes = [mob("sulfur_cube", 3 + 4 * i, 8, 5 + i, f"cube{i}") for i in range(3)]
    actions = commands(1, "data merge entity $cube0 {Size:1}", "data merge entity $cube1 {Size:1}")
    items = "tnt shears magma_block shears slime_block shears tnt flint_and_steel water_bucket bucket".split()
    actions += [
        interacted(3 + i, f"cube{i % 2}", item) for i, item in enumerate(item for item in items for _ in range(2))
    ]
    more = {"setup": [*GROUND, *FENCE], "entities": [steve((6.5, -60, 6.5), game_mode="survival"), *cubes]}
    return 200, actions, {**more, "player_state": True}


@situation
def pets():
    pets = [
        mob(kind, 3 + 2 * i, 8 + i % 2, 5 + i, f"{kind}{i}")
        for i, kind in enumerate(("wolf", "wolf", "cat", "cat", "wolf"))
    ]
    actions = commands(1, f"execute as @e[type=!player] run data merge entity @s {{Owner:{STEVES},Health:9f}}")
    actions += commands(1, "data merge entity $wolf4 {Owner:[I;1,2,3,4]}", "time set 1000")
    items = [("wolf0", "beef"), ("wolf0", "red_dye"), ("wolf0", "wolf_armor"), ("cat2", "cod"), ("cat2", "blue_dye")]
    actions += [interacted(3 + i, name, item) for i, (name, item) in enumerate(items)]
    actions += [interacted(10, "wolf0"), *commands(12, "damage $wolf0 60 mob_attack")]
    actions += [interacted(14, "wolf0", "armadillo_scute"), interacted(16, "wolf0", "shears"), interacted(20, "wolf0")]
    actions += [
        interacted(22 + i, name, food, count=9)
        for i, (name, food) in enumerate((("wolf0", "beef"), ("wolf1", "beef"), ("cat2", "cod"), ("cat3", "cod")))
    ]
    actions += [
        interacted(30 + i, name, food, count=9)
        for i, (name, food) in enumerate((("wolf0", "beef"), ("wolf1", "beef"), ("cat2", "cod"), ("cat3", "cod")))
    ]
    actions += [*commands(150, "summon zombie 13 -60 13"), *hits(152, "cat3")]
    actions += [
        *commands(200, "tp steve 28 -60 28"),
        *commands(300, "damage steve 1 mob_attack by @e[type=zombie,limit=1]"),
    ]
    more = {"setup": GROUND, "region": WIDE, "entities": [steve((6.5, -60, 6.5), game_mode="survival"), *pets]}
    return 420, actions, {**more, "player_state": True}


@situation
def parrots_near_monsters():
    lines = [f"summon {kind} {x} -60 12 {{NoAI:1b}}" for x, kind in ((4, "zombie"), (8, "creeper"), (12, "blaze"))]
    lines += ["setblock 8 -60 4 jukebox"]
    actions = [*commands(1, *lines), used_on(20, [8, -60, 4], "music_disc_cat"), interacted(30, "parrot0", "cookie")]
    entities = [
        steve((8.5, -60, 6.5), game_mode="survival"),
        *(mob("parrot", 4 + 4 * i, 8, 5 + i, f"parrot{i}") for i in range(3)),
    ]
    return 900, actions, {"setup": [*GROUND, *FENCE], "entities": entities}


@situation
def pufferfish_and_squid():
    fish = [entity(f"pufferfish{i}", "pufferfish", [6.5 + 3 * i, -58, 8.5], 8 + i) for i in range(2)]
    actions = commands(
        1, "fill 1 -62 1 14 -56 14 water", "summon squid 4 -58 4", "summon glow_squid 12 -58 12", "summon cod 7 -58 9"
    )
    actions += [
        *commands(60, "damage @e[type=squid,limit=1] 1 player_attack by steve"),
        *commands(100, "tp steve 6.5 -58 8.5"),
    ]
    actions += [interacted(200, "pufferfish0", "water_bucket")]
    entities = [steve((3.5, -55, 3.5), game_mode="survival"), *fish]
    return (
        260,
        actions,
        {"entities": entities, "region": [[0, -63, 0], [15, -50, 15]], "setup": GROUND, "player_state": True},
    )


@situation
def effects_on_death():
    effects = "infested weaving wind_charged oozing".split()
    lines = [
        f"summon cow {2 + 4 * i} -60 8 {{active_effects:[{{id:{effect},duration:900}}]}}"
        for i, effect in enumerate(effects)
    ]
    hurt = [command(3 + i, "execute as @e[type=cow] run damage @s 1 generic") for i in range(0, 60, 12)]
    actions = [*commands(1, *lines, "summon zombie 14 -60 14"), *hurt, *commands(80, "kill @e[type=cow]")]
    return 120, actions, {"setup": [*GROUND, *FENCE], "rules": {"mob_griefing": "true"}}


@situation
def wither_leaves_roses():
    lines = [f"summon {kind} {x} -60 10 {{NoAI:1b}}" for x, kind in ((3, "cow"), (7, "pig"), (11, "sheep"))]
    lines += ["summon wither 8 -56 4 {NoAI:1b}", "setblock 11 -60 10 stone_slab"]
    kills = commands(
        5, "execute as @e[type=!wither,type=!player] run damage @s 90 wither_skull by @e[type=wither,limit=1]"
    )
    return 30, [*commands(1, *lines), *kills], {"entities": [], "rules": {"mob_griefing": "true"}}


@situation
def dolphins_jump():
    lines = ["fill -14 -63 -14 29 -57 29 water", "fill -15 -63 -15 30 -56 30 glass outline"]
    dolphins = [entity(f"dolphin{i}", "dolphin", [2.5 + 4 * i, -58.5, 8.5 + i], 8 + i) for i in range(5)]
    actions = [*commands(1, *lines), packet(5, "player_input", b"\x41")]
    actions += [packet(6, "player_command", varint(1) + varint(1) + varint(0), target="steve")]
    more = {
        "entities": [steve((8.5, -58, 6.5), client=True, game_mode="survival"), *dolphins],
        "region": WIDE,
        "setup": GROUND,
    }
    return 900, actions, more


@situation
def monsters_pick_up_gear():
    lines = [
        f"summon {kind} {3 + 3 * i} -60 8 {{CanPickUpLoot:1b,PersistenceRequired:1b}}"
        for i, kind in enumerate(("zombie", "skeleton", "piglin", "fox", "wither_skeleton"))
    ]
    gear = "leather_helmet iron_helmet golden_helmet iron_chestplate wooden_sword iron_sword diamond_sword[damage=9] iron_axe bow crossbow trident shield leather_boots iron_boots[enchantments={protection:1}] turtle_helmet carved_pumpkin".split()
    drops = [
        command(
            5 + i * 12,
            f"execute at @e[type=!item,type=!player] run summon item ~ ~1 ~ {{Item:{{id:{item.split('[')[0]},count:1{',components:{enchantments:{protection:1}}' if '[ench' in item else ''}}}}}",
        )
        for i, item in enumerate(gear)
    ]
    kill = commands(230, "kill @e[type=!item,type=!player]")
    return (
        240,
        [*commands(1, *lines), *drops, *kill],
        {
            "setup": [*GROUND, *FENCE],
            "time": 18000,
            "rules": {"mob_griefing": "true", "mob_drops": "true"},
            "entities": [],
        },
    )


@situation
def monsters_spawn_armed():
    kinds = "zombie husk drowned skeleton stray zombie_villager piglin zombified_piglin pillager vindicator bogged wither_skeleton spider".split()
    lines = [f"summon {kind} {1 + i} -60 {1 + row}" for row in range(14) for i, kind in enumerate(kinds)]
    actions = [command(2 + i // 13, line) for i, line in enumerate(lines)]
    return (
        40,
        [*commands(1, "time set 3000000"), *actions, *commands(35, "kill @e[type=!player]")],
        {"difficulty": "hard", "entities": []},
    )
