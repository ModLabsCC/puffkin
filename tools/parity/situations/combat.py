"""Weapons, projectiles and explosions."""

from generate import GROUND, entity, steve

from .common import FENCE, WIDE, commands, hits, mob, situation, used


@situation
def spears():
    kinds = "zombie husk zombified_piglin piglin skeleton".split()
    lines = [
        f"summon {kind} {2 + 3 * i} -60 3 {{equipment:{{mainhand:{{id:iron_spear}}}}}}" for i, kind in enumerate(kinds)
    ]
    lines += ["execute as @e[type=piglin] run data merge entity @s {IsImmuneToZombification:1b}"]
    return (
        500,
        commands(1, *lines),
        {"setup": [*GROUND, *FENCE], "time": 18000, "entities": [steve((8.5, -60, 12.5), game_mode="survival")]},
    )


@situation
def spears_on_horses():
    rider = "Passengers:[{id:zombie,equipment:{mainhand:{id:iron_spear}}}]"
    lines = [f"summon {kind} {4 + 6 * i} -60 3 {{{rider}}}" for i, kind in enumerate(("zombie_horse", "camel_husk"))]
    return (
        500,
        commands(1, *lines),
        {"time": 18000, "region": WIDE, "entities": [steve((8.5, -60, 22.5), game_mode="survival")]},
    )


@situation
def shield_against_a_ravager():
    lines = ["summon ravager 8 -60 13", "effect give steve resistance 100 3", "fill 2 -60 14 13 -59 14 oak_leaves"]
    actions = [*commands(1, *lines), used(5, "shield")]
    return (
        400,
        actions,
        {
            "entities": [steve((8.5, -60, 5.5), client=True, game_mode="survival")],
            "rules": {"mob_griefing": "true"},
            "player_state": True,
        },
    )


@situation
def crossbows():
    stars = "firework_rocket[fireworks={explosions:[{shape:large_ball,colors:[I;255]}]}] 9"
    lines = [
        "summon cow 8 -60 13 {NoAI:1b}",
        "summon pig 7 -60 13 {NoAI:1b}",
        "item replace entity steve weapon.offhand with " + stars,
    ]
    lines += ["item replace entity steve weapon.mainhand with crossbow[enchantments={multishot:1,quick_charge:3}]"]
    actions = [*commands(1, *lines), used(3), {"tick": 40, "op": "release_item", "entity": "steve"}, used(45)]
    actions += [
        *commands(
            60,
            "item replace entity steve weapon.offhand with tipped_arrow[potion_contents=poison] 9",
            "item replace entity steve weapon.mainhand with crossbow[enchantments={piercing:3}]",
        )
    ]
    actions += [used(62), {"tick": 95, "op": "release_item", "entity": "steve"}, used(98)]
    entities = [{**steve((8.5, -60, 5.5), client=True, game_mode="survival"), "rot": [0, 6]}]
    return 130, actions, {"entities": entities, "player_state": True}


@situation
def falling_attacks():
    actions = [
        *commands(
            1,
            "summon cow 8 -60 10 {Invulnerable:0b,NoAI:1b,Health:900f,attributes:[{id:max_health,base:900}]}",
            "summon iron_golem 6 -60 10 {NoAI:1b}",
        )
    ]
    weapons = [
        "mace[enchantments={density:3,wind_burst:2}]",
        "mace[enchantments={breach:3}]",
        "diamond_sword[enchantments={sweeping_edge:3,smite:3}]",
        "trident[enchantments={impaling:4}]",
    ]
    for i, weapon in enumerate(weapons):
        start = 5 + i * 50
        actions += [
            *commands(start, f"item replace entity steve weapon.mainhand with {weapon}", "tp steve 8.5 -50 9.0"),
            *({**hit, "fall_distance": 6} for hit in hits(start + 15, "cow")),
        ]
    entities = [steve(game_mode="survival"), mob("cow", 9, 8, 9)]
    return 220, actions, {"entities": entities, "player_state": True}


@situation
def explosions():
    lines = [
        "summon creeper 4 -60 4 {ignited:1b,powered:1b}",
        "summon skeleton 5 -60 5",
        "summon zombie 3 -60 5",
        "summon tnt 12 -60 4 {fuse:20}",
        "fill 11 -60 6 13 -59 6 oak_fence_gate[facing=north]",
        "setblock 10 -60 4 bell",
        "setblock 12 -60 2 lever",
        "setblock 10 -60 6 oak_door[half=lower]",
        "setblock 10 -59 6 oak_door[half=upper]",
    ]
    lines += [
        "fill 2 -60 10 6 -60 14 water",
        "summon tnt 4 -60 12 {fuse:30}",
        "summon end_crystal 12 -60 12",
        "setblock 13 -60 13 tnt",
        "setblock 14 -60 12 chest{Items:[{Slot:0b,id:stick,count:3}]}",
        "summon tnt_minecart 9 -60 13 {fuse:40}",
        "summon armor_stand 10 -60 12",
    ]
    actions = [
        *commands(1, *lines),
        *hits(60, "crystal"),
        *commands(80, "tp steve 8.5 -58 3.5"),
        used(82, "wind_charge"),
    ]
    entities = [
        {**steve((8.5, -60, 8.5), client=False, game_mode="survival"), "rot": [0, 90]},
        entity("crystal", "end_crystal", [8.5, -57, 14.5], 9),
    ]
    return (
        160,
        [*commands(1, "effect give steve resistance 100 4"), *actions],
        {"entities": entities, "player_state": True, "rules": {"mob_griefing": "true"}},
    )


@situation
def tridents():
    lines = [
        "summon cow 8 -60 13 {NoAI:1b,Health:90f,attributes:[{id:max_health,base:90}]}",
        "setblock 5 -60 13 lightning_rod",
        "fill 1 -61 1 3 -61 3 water",
    ]
    actions = commands(1, *lines)
    for i, (enchantment, yaw) in enumerate(
        (("channeling:1", 0), ("loyalty:3", 0), ("channeling:1", 31), ("riptide:3", 0), ("loyalty:1,impaling:3", 180))
    ):
        actions += commands(
            2 + i * 60,
            f"item replace entity steve weapon.mainhand with trident[enchantments={{{enchantment}}}]",
            f"tp steve 8.5 -60 7.5 {yaw} 5",
        )
        actions += [used(3 + i * 60), {"tick": 18 + i * 60, "op": "release_item", "entity": "steve"}]
    more = {
        "weather": "thunder",
        "entities": [steve(client=True, game_mode="survival")],
        "player_state": True,
        "region": [[0, -61, 0], [15, -40, 15]],
    }
    return 320, actions, more


@situation
def arrows_hit_blocks():
    targets = [
        "target",
        "bell",
        "decorated_pot",
        "chorus_flower",
        "tnt",
        "campfire[lit=false]",
        "candle",
        "oak_button[face=floor]",
        "pointed_dripstone",
        "tripwire",
        "lightning_rod",
        "honey_block",
        "slime_block",
    ]
    lines = [f"setblock {1 + i} -60 12 {target}" for i, target in enumerate(targets)] + [
        "setblock 1 -60 13 comparator[facing=north]"
    ]
    shots = [
        f"summon arrow {1.5 + i} -57 12.5 {{Motion:[0d,-1d,0d],HasVisualFire:1b,Fire:200s,pickup:1b}}"
        for i in range(len(targets))
    ]
    shots += [f"summon trident {1.5 + i} -57 12.5 {{Motion:[0d,-1d,0d]}}" for i in (3, 8, 2)]
    shots += [
        f"summon {kind} {1.5 + i} -57 5.5 {{Motion:[0d,-1d,0d]}}"
        for i, kind in enumerate(
            (
                "small_fireball",
                "fireball",
                "wind_charge",
                "dragon_fireball",
                "wither_skull",
                "llama_spit",
                "shulker_bullet",
                "experience_bottle",
                "snowball",
                "breeze_wind_charge",
            )
        )
    ]
    lines += [
        "setblock 5 -60 5 campfire",
        "setblock 6 -60 5 candle[lit=true]",
        "setblock 7 -60 5 fire",
        "setblock 12 -60 5 campfire",
    ]
    water = commands(
        40,
        "summon splash_potion 12.5 -58 5.5 {Item:{id:splash_potion,count:1,components:{potion_contents:{potion:water}}}}",
        "summon lingering_potion 6.5 -58 5.5 {Item:{id:lingering_potion,count:1,components:{potion_contents:{potion:swiftness}}}}",
    )
    bow = [
        *commands(
            50,
            "item replace entity steve weapon.mainhand with bow[enchantments={flame:1,punch:2,power:3}]",
            "give steve arrow 9",
            "setblock 8 -59 14 target",
        ),
        used(52),
        {"tick": 75, "op": "release_item", "entity": "steve"},
    ]
    more = {
        "entities": [{**steve((8.5, -60, 9.5), client=True, game_mode="survival"), "rot": [0, 0]}],
        "player_state": True,
        "rules": {"mob_griefing": "true"},
    }
    return 120, [*commands(1, *lines), *commands(3, *shots), *water, *bow], more
