"""Blocks and redstone."""

from generate import command, entity, packet, steve, varint

from .common import button, commands, le_float, place, quick, situation, text, used_on


@situation
def trial_spawner_and_vault():
    config = "minecraft:trial_chamber/melee/zombie"
    spawner = f"setblock 5 -60 5 trial_spawner{{normal_config:'{config}/normal',ominous_config:'{config}/ominous'}}"
    reward = "key_item:{id:ominous_trial_key},loot_table:'chests/trial_chambers/reward_ominous'"
    ominous = f"setblock 10 -60 11 vault[ominous=true]{{config:{{{reward}}}}}"
    actions = commands(1, spawner, "setblock 8 -60 11 vault", ominous)
    actions += [command(tick, "kill @e[type=zombie]") for tick in range(150, 900, 50)]
    actions += [
        used_on(60, [8, -60, 11], "trial_key", "north"),
        used_on(70, [10, -60, 11], "ominous_trial_key", "north"),
        *commands(900, "effect give steve trial_omen 1000"),
    ]
    return (
        1200,
        actions,
        {
            "entities": [steve(game_mode="survival")],
            "block_entities": True,
            "difficulty": "normal",
            "rules": {"spawn_mobs": "true", "spawn_monsters": "true"},
        },
    )


def circuits(*features):
    lines = [
        "fill 1 -60 1 13 -60 1 redstone_wire",
        "fill 13 -60 1 13 -60 9 redstone_wire",
        "setblock 1 -60 2 lever[face=floor]",
    ]
    lines += [
        "setblock 5 -60 5 stone",
        "fill 5 -59 5 9 -59 5 redstone_wire",
        "setblock 4 -60 5 redstone_wire",
        "fill 6 -60 5 9 -60 5 stone",
    ]
    lines += [
        "setblock 3 -60 5 lever[face=floor]",
        "setblock 13 -60 10 redstone_lamp",
        "setblock 7 -60 2 sticky_piston[facing=up]",
    ]
    pulls = [used_on(tick, pos) for tick in (5, 15, 25, 35) for pos in ([1, -60, 2], [3, -60, 5])]
    return 50, [*commands(1, *lines), *pulls], {"features": list(features), "entities": [steve((3.5, -60, 3.5))]}


@situation
def redstone_experiment():
    return circuits("minecraft:redstone_experiments")


@situation
def redstone_without_experiment():
    return circuits()


@situation
def minecart_experiment():
    rail = lambda x, z, shape, kind="rail": f"setblock {x} -60 {z} {kind}[shape={shape}]"
    lines = [rail(1, 1, "south_east"), rail(14, 1, "south_west"), rail(1, 13, "north_east"), rail(14, 13, "north_west")]
    lines += [rail(x, z, "east_west", "powered_rail" if x % 4 == 0 else "rail") for x in range(2, 14) for z in (1, 13)]
    lines += [rail(x, z, "north_south") for z in range(2, 13) for x in (1, 14)] + [
        "fill 2 -61 1 13 -61 1 redstone_block",
        "fill 2 -61 13 13 -61 13 redstone_block",
    ]
    carts = [
        entity(f"cart{i}", kind, [5.5 + 3 * i, -60, 1.5], 5 + i, motion=[0.4, 0, 0])
        for i, kind in enumerate(("minecart", "furnace_minecart"))
    ]
    ride = commands(20, "ride steve mount $cart0") + commands(150, "ride steve dismount")
    more = {"features": ["minecraft:minecart_improvements"], "entities": [steve(client=True), *carts]}
    return 220, [*commands(1, *lines), *ride], more


@situation
def bone_meal():
    lines = ["fill 1 -61 1 7 -61 7 netherrack", "setblock 4 -61 3 crimson_nylium", "setblock 4 -61 5 warped_nylium"]
    lines += ["setblock 3 -61 4 crimson_nylium", "fill 9 -62 1 14 -61 7 water", "fill 9 -63 1 14 -63 7 sand"]
    lines += [
        "setblock 2 -60 10 small_dripleaf[half=lower]",
        "setblock 2 -59 10 small_dripleaf[half=upper]",
        "setblock 2 -61 10 clay",
    ]
    lines += ["setblock 5 -60 10 big_dripleaf_stem", "setblock 5 -59 10 big_dripleaf", "setblock 8 -61 10 moss_block"]
    lines += [
        "setblock 11 -61 10 rooted_dirt",
        "setblock 11 -62 10 air",
        "setblock 13 -60 10 twisting_vines_plant",
        "setblock 13 -59 10 twisting_vines",
    ]
    targets = (
        [[4, -61, 4]] * 2
        + [[12, -63, 4], [10, -63, 3]] * 2
        + [[2, -60, 10], [5, -60, 10], [8, -61, 10], [11, -61, 10], [13, -60, 10], [13, -59, 10]] * 2
    )
    actions = [*commands(1, *lines), *(used_on(3 + i, pos, "bone_meal") for i, pos in enumerate(targets))]
    more = {"entities": [steve((8.5, -60, 8.5), game_mode="creative")], "region": [[0, -63, 0], [15, -50, 15]]}
    return 40, actions, {**more, "world": {"biome": "minecraft:warm_ocean"}}


@situation
def dispensers_do_their_work():
    kinds = [
        ("potion[potion_contents=water]", "dirt"), ("minecart", "rail"), ("shears", "beehive[honey_level=5]"),
        ("glass_bottle", "beehive[honey_level=5]"), ("flint_and_steel", "campfire[lit=false]"), ("fire_charge", "stone"),
        ("flint_and_steel", "tnt"), ("glass_bottle", "water"), ("bucket", "water"), ("bucket", "powder_snow"), ("oak_boat", "water"),
        ("oak_chest_boat", "air"), ("bone_meal", "wheat"), ("honeycomb", "copper_block"), ("glowstone", "respawn_anchor"),
        ("creeper_head", "air"), ("carved_pumpkin", "air"), ("shulker_box", "air"), ("armor_stand", "air"), ("tnt", "air"),
        ("powder_snow_bucket", "air"), ("lava_bucket", "air"), ("cow_spawn_egg", "air"), ("candle", "air"), ("flint_and_steel", "candle"),
        ("tnt_minecart", "powered_rail"), ("glass_bottle", "air"), ("wind_charge", "air"),
    ]  # fmt: skip
    lines = []
    for i, (item, target) in enumerate(kinds):
        x, z = 1 + i % 7 * 2, 2 + i // 7 * 3
        lines += [f"setblock {x} -60 {z} {target}", f"setblock {x} -60 {z + 1} dispenser[facing=north]"]
        lines += [f"item replace block {x} -60 {z + 1} container.4 with {item}"]
    power = [
        command(tick, f"fill 1 -61 {3 + row * 3} 14 -61 {3 + row * 3} {block}")
        for row in range(4)
        for tick, block in ((5, "redstone_block"), (12, "stone"), (20, "redstone_block"))
    ]
    more = {"entities": [], "block_entities": True, "region": [[0, -61, 0], [15, -50, 15]]}
    return 60, [*commands(1, *lines), *power], more


@situation
def dispensers_dress_and_shear():
    armed = [
        ("shears", "sheep"),
        ("saddle", "horse"),
        ("iron_horse_armor", "horse"),
        ("chest", "donkey"),
        ("iron_helmet", "zombie"),
    ]
    armed += [
        ("white_carpet", "llama"),
        ("brush", "armadillo"),
        ("shears", "snow_golem"),
        ("shears", "bogged"),
        ("wolf_armor", "wolf"),
        ("iron_chestplate", "armor_stand"),
        ("shears", "mooshroom"),
    ]
    lines = []
    for i, (item, target) in enumerate(armed):
        x, z = 1 + i % 6 * 2, 2 + i // 6 * 5
        lines += [
            f"summon {target} {x}.5 -60 {z}.5 {{NoAI:1b,Tame:1b}}",
            f"setblock {x} -60 {z + 1} dispenser[facing=north]",
        ]
        lines += [
            f"item replace block {x} -60 {z + 1} container.0 with {item}",
            f"setblock {x} -59 {z + 1} redstone_block",
        ]
    return 40, commands(1, *lines), {"entities": [], "block_entities": True}


@situation
def crafters():
    lines = [
        "setblock 8 -60 8 crafter[orientation=west_up]",
        "setblock 7 -60 8 chest",
        "setblock 8 -59 8 hopper[facing=down]",
    ]
    lines += [
        "setblock 8 -58 8 chest",
        "setblock 9 -60 8 comparator[facing=west]",
        "setblock 12 -60 8 crafter[orientation=up_north]",
    ]
    lines += [
        f"item replace block 12 -60 8 container.{i} with {item}"
        for i, item in enumerate(("oak_planks 9", "stone 1", "oak_planks 1", "stick 5"))
    ]
    lines += [f"item replace block 8 -58 8 container.{i} with oak_planks 20" for i in range(4)]
    actions = [*commands(1, *lines), used_on(3, [12, -60, 8], face="north")]
    actions += [packet(5, "container_slot_state_changed", varint(slot) + varint(1) + b"\0") for slot in (4, 5, 8)]
    actions += [packet(6, "container_slot_state_changed", varint(5) + varint(1) + b"\1"), *quick(7, 0, 1, 2)]
    actions += [
        command(tick + part * 5, f"setblock {x} -60 9 {block}")
        for tick in (60, 100, 200, 260)
        for part, block in enumerate(("redstone_block", "air"))
        for x in (8, 12)
    ]
    more = {
        "entities": [steve((12.5, -60, 5.5), client=True, game_mode="survival")],
        "block_entities": True,
        "player_state": True,
    }
    return 280, actions, more


@situation
def growth():
    lines = ["fill 1 -55 1 14 -55 3 dripstone_block", "fill 2 -54 2 5 -54 2 water", "fill 7 -54 2 10 -54 2 lava"]
    lines += [f"setblock {x} -56 2 pointed_dripstone[vertical_direction=down]" for x in (2, 4, 7, 9, 12)]
    lines += [
        "setblock 2 -60 2 dripstone_block",
        "setblock 4 -60 2 cauldron",
        "setblock 7 -60 2 cauldron",
        "setblock 9 -61 2 dripstone_block",
    ]
    lines += [
        "fill 1 -61 5 14 -61 6 grass_block",
        "fill 1 -61 5 3 -61 6 dirt",
        "fill 5 -61 5 6 -61 6 mycelium",
        "fill 7 -60 6 8 -60 6 oak_leaves",
    ]
    plants = "kelp sugar_cane bamboo_sapling cactus chorus_flower vine cocoa twisting_vines nether_wart sweet_berry_bush wheat pumpkin_stem".split()
    ground = "sand sand dirt sand end_stone stone jungle_log warped_nylium soul_sand dirt farmland farmland".split()
    lines += [f"setblock {1 + i} -61 9 {block}" for i, block in enumerate(ground)] + ["fill 0 -61 10 15 -61 10 water"]
    lines += [f"setblock {1 + i} -60 9 {block}" for i, block in enumerate(plants)]
    lines += [
        f"setblock {1 + i * 2} -60 13 {block}"
        for i, block in enumerate(
            ("ice", "snow", "copper_block", "budding_amethyst", "oak_sapling", "dried_ghast", "flowering_azalea")
        )
    ]
    lines += ["setblock 1 -59 13 glowstone", "gamerule random_tick_speed 300"]
    more = {"entities": [steve((8.5, -60, 11.5))], "region": [[0, -61, 0], [15, -45, 15]]}
    return 200, commands(1, *lines), {**more, "rules": {"advance_time": "true"}}


@situation
def pistons_move_entities():
    lines = []
    for x, block in ((2, "slime_block"), (6, "honey_block"), (10, "stone")):
        lines += [
            f"setblock {x} -60 4 sticky_piston[facing=south]",
            f"setblock {x} -60 5 {block}",
            f"setblock {x + 1} -60 5 {block}",
        ]
        lines += [
            f"summon pig {x}.5 -59 5.5 {{NoAI:0b}}",
            f"summon item {x}.5 -59 5.5 {{Item:{{id:stick,count:1}}}}",
            f"summon cow {x}.5 -60 7.5",
            f"summon armor_stand {x + 1}.5 -59 5.5",
        ]
    lines += [
        "setblock 6 -60 11 sticky_piston[facing=up]",
        "fill 6 -59 11 9 -59 11 slime_block",
        "fill 9 -58 11 9 -58 13 honey_block",
        "setblock 7 -58 11 oak_planks",
        "summon pig 7.5 -57 11.5",
        "summon tnt 8.5 -58 11.5 {fuse:70}",
    ]
    lines += [
        "setblock 12 -60 11 piston[facing=up]",
        "fill 12 -59 11 12 -59 13 slime_block",
        "setblock 13 -59 12 slime_block",
        "setblock 13 -58 12 slime_block",
        "setblock 12 -58 13 slime_block",
    ]
    places = [(2, 3), (6, 3), (10, 3), (6, 10), (12, 10)]
    power = [
        command(tick, f"setblock {x} -60 {z} {block}")
        for start in range(5, 60, 16)
        for tick, block in ((start, "redstone_block"), (start + 8, "air"))
        for x, z in places
    ]
    return 80, [*commands(1, *lines), *power], {"entities": []}


@situation
def fire_around_obsidian():
    lines = [
        "fill 4 -60 10 7 -56 10 obsidian",
        "fill 5 -59 10 6 -57 10 air",
        "fill 10 -58 10 13 -54 10 crying_obsidian",
        "fill 11 -57 10 12 -55 10 air",
        "setblock 2 -60 5 oak_log",
        "setblock 3 -60 5 soul_sand",
        "setblock 13 -60 5 campfire[lit=false]",
    ]
    actions = [
        *commands(1, *lines),
        used_on(3, [4, -58, 10], "flint_and_steel", "east"),
        used_on(5, [10, -56, 10], "fire_charge", "east"),
    ]
    actions += [
        used_on(7 + i, pos, item, face)
        for i, (pos, item, face) in enumerate(
            (
                ([2, -60, 5], "flint_and_steel", "north"),
                ([3, -60, 5], "fire_charge", "up"),
                ([13, -60, 5], "fire_charge", "up"),
                ([8, -61, 3], "flint_and_steel", "up"),
            )
        )
    ]
    return 60, actions, {"entities": [steve(game_mode="survival")], "player_state": True}


@situation
def scaffolding():
    actions = [used_on(2, [8, -61, 10], "scaffolding")] + [
        used_on(3 + i, [8, -60, 10], "scaffolding", "north") for i in range(4)
    ]
    actions += [used_on(8 + i, [8, -60, 10], "scaffolding", "up", sneak=True) for i in range(3)] + [
        used_on(12 + i, [8, -59, 10], "scaffolding", "west", sneak=i > 6) for i in range(9)
    ]
    actions += [*commands(30, "setblock 8 -60 10 air"), used_on(50, [6, -61, 4], "powder_snow_bucket")]
    return 80, actions, {"entities": [steve(game_mode="survival")], "player_state": True}


@situation
def sponges_and_blocks_that_fall():
    lines = [
        "fill 1 -61 1 7 -60 7 water",
        "setblock 4 -60 4 sponge",
        "summon falling_block 10 -55 3 {BlockState:{Name:anvil},HurtEntities:1b,FallHurtAmount:2f,FallHurtMax:40}",
    ]
    lines += [
        "fill 9 -60 9 14 -60 9 torch",
        "fill 9 -61 12 14 -61 12 water",
        "summon cow 10 -60 3 {NoAI:1b}",
        "setblock 12 -60 3 oak_slab",
    ]
    blocks = "sand red_concrete_powder gravel dragon_egg pointed_dripstone suspicious_sand".split()
    lines += [
        f"summon falling_block {9 + i} -55 {z} {{BlockState:{{Name:{block}}},Time:1}}"
        for i, block in enumerate(blocks)
        for z in (9, 12)
    ]
    lines += [
        "summon falling_block 12 -55 3 {BlockState:{Name:sand},Time:1}",
        "summon falling_block 14 -55 3 {BlockState:{Name:chest},Time:1,TileEntityData:{Items:[{Slot:0b,id:stick,count:3}]}}",
        "summon falling_block 14 -52 5 {BlockState:{Name:sand},Time:598}",
    ]
    return 60, commands(1, *lines), {"entities": [], "block_entities": True}


@situation
def signs():
    click_event = '{text:"x",click_event:{action:"run_command",command:"setblock 1 -60 1 stone"}}'
    lines = [
        f'setblock 6 -60 10 oak_sign{{front_text:{{messages:[{click_event},"","",""]}}}}',
        "setblock 10 -60 10 oak_hanging_sign",
        "setblock 10 -59 10 stone",
    ]
    actions = [
        *commands(1, *lines),
        used_on(3, [8, -61, 10], "oak_sign"),
        packet(5, "sign_update", place(8, -60, 10) + b"".join(map(text, ("a", "b", "", "d"))) + b"\0"),
    ]
    actions += [
        used_on(7 + i, [8, -60, 10], item, "north")
        for i, item in enumerate(("glow_ink_sac", "red_dye", "ink_sac", "honeycomb", "blue_dye", "stick"))
    ]
    actions += [
        used_on(15, [6, -60, 10], face="north"),
        used_on(17, [10, -60, 10], face="north"),
        *commands(20, "setblock 8 -61 10 air"),
    ]
    return (
        30,
        actions,
        {"entities": [steve(client=True, game_mode="survival")], "block_entities": True, "player_state": True},
    )


@situation
def lecterns():
    book = (
        '{Book:{id:written_book,count:1,components:{written_book_content:{title:"T",author:"A",pages:["1","2","3"]}}}}'
    )
    lines = [
        f"setblock 8 -60 10 lectern[has_book=true]{book}",
        "setblock 9 -60 10 comparator[facing=west]",
        "setblock 7 -60 10 redstone_wire",
    ]
    actions = [
        *commands(1, *lines),
        used_on(3, [8, -60, 10], face="north"),
        button(5, 2),
        button(8, 2),
        button(11, 1),
        button(14, 102),
        button(20, 3),
    ]
    actions += [packet(22, "container_close", b"\1"), *commands(25, "setblock 8 -60 10 air destroy")]
    return (
        40,
        actions,
        {"entities": [steve(client=True, game_mode="survival")], "block_entities": True, "player_state": True},
    )


@situation
def geysers():
    lines = []
    for x, below in ((2, "magma_block"), (6, "lava"), (10, "stone"), (13, "soul_sand")):
        lines += [
            f"fill {x - 1} -61 7 {x + 1} -59 9 stone",
            f"setblock {x} -61 8 {below}",
            f"setblock {x} -60 8 potent_sulfur",
            f"setblock {x} -59 8 water",
            f"summon pig {x} -58 8",
        ]
    return 700, commands(1, *lines), {"entities": [steve(client=True)], "block_entities": True}


@situation
def structure_blocks_save():
    lines = [
        "fill 2 -60 2 4 -58 4 oak_planks hollow",
        "setblock 3 -60 2 oak_door[half=lower]",
        "setblock 3 -59 2 oak_door[half=upper]",
        "setblock 2 -59 3 chest{Items:[{Slot:0b,id:stick,count:3}]}",
        "setblock 4 -58 3 structure_void",
        "summon pig 3 -59 3 {NoAI:1b}",
        "summon item_frame 5 -59 3 {Facing:5b,Item:{id:stick}}",
    ]
    size = 'posX:1,posY:0,posZ:1,sizeX:4,sizeY:4,sizeZ:4,ignoreEntities:0b,name:"a:house"'
    lines += [
        f'setblock 1 -60 1 structure_block[mode=save]{{mode:"SAVE",{size}}}',
        'setblock 10 -60 1 structure_block[mode=corner]{mode:"CORNER",name:"a:corner"}',
        'setblock 14 -56 5 structure_block[mode=corner]{mode:"CORNER",name:"a:corner"}',
    ]
    actions = [*commands(1, *lines), *commands(3, "setblock 1 -61 1 redstone_block")]
    actions += commands(
        5,
        f'setblock 8 -60 8 structure_block[mode=load]{{mode:"LOAD",{size.replace("posX:1", "posX:0")},rotation:"CLOCKWISE_90",integrity:1f}}',
        "setblock 8 -61 8 redstone_block",
    )
    actions += commands(
        8,
        "place template a:house 2 -60 10 180 front_back 0.7 5",
        'setblock 1 -56 14 structure_block[mode=data]{mode:"DATA",metadata:"x"}',
    )
    save = (
        varint(0)
        + text("a:house")
        + bytes([1, 0, 1, 4, 4, 4])
        + varint(0)
        + varint(0)
        + text("")
        + le_float(1)
        + varint(0)
        + b"\0"
    )
    actions += [*commands(9, "op @a"), packet(10, "set_structure_block", place(1, -60, 1) + varint(1) + save)]
    scan = (
        varint(0)
        + text("a:corner")
        + bytes([0, 1, 0, 4, 4, 4])
        + varint(0)
        + varint(0)
        + text("")
        + le_float(1)
        + varint(0)
        + b"\0"
    )
    actions += [
        *commands(11, "setblock 12 -60 12 structure_block[mode=save]"),
        packet(12, "set_structure_block", place(12, -60, 12) + varint(3) + scan),
    ]
    return (
        20,
        actions,
        {"entities": [steve((8.5, -60, 5.5), client=True, game_mode="creative")], "block_entities": True},
    )


@situation
def spawners():
    many = "{SpawnPotentials:[{weight:2,data:{entity:{id:pig}}},{weight:1,data:{entity:{id:cow},custom_spawn_rules:{sky_light_limit:15,block_light_limit:15}}}],Delay:5s,MinSpawnDelay:9s,MaxSpawnDelay:20s,SpawnCount:3s,MaxNearbyEntities:9s,RequiredPlayerRange:20s,SpawnRange:3s}"
    one = '{SpawnData:{entity:{id:zombie,equipment:{head:{id:iron_helmet}},Pos:[5d,-58d,12d]},equipment:{loot_table:"equipment/trial_chamber",slot_drop_chances:0f}},Delay:3s,MinSpawnDelay:9s,MaxSpawnDelay:10s,SpawnCount:2s}'
    lines = [
        f"setblock 4 -60 4 spawner{many}",
        f"setblock 12 -60 12 spawner{one}",
        "setblock 4 -60 12 spawner{SpawnData:{entity:{id:cod}},Delay:3s}",
        "setblock 12 -60 4 spawner{SpawnData:{entity:{}},Delay:3s}",
    ]
    more = {
        "entities": [steve()],
        "time": 18000,
        "rules": {"spawn_mobs": "true", "advance_time": "false"},
        "block_entities": True,
    }
    return 200, commands(1, *lines), more
