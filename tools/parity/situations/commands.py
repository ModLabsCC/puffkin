"""Commands, functions, loot tables and scores."""

from generate import command, entity, packet, steve, varint

from .common import alex, commands, hits, mob, packed, place, situation, text


@situation
def command_blocks():
    actions = commands(1, "setblock 5 -60 5 command_block", "setblock 6 -60 5 chain_command_block[facing=east]")
    actions += commands(1, "setblock 7 -60 5 repeating_command_block", "op @a")
    for mode, (x, flags) in enumerate(((5, 1), (6, 5), (7, 7))):
        data = place(x, -60, 5) + text(f"setblock {x} -58 5 stone") + varint((mode + 1) % 3) + bytes([flags])
        actions.append(packet(3 + mode, "set_command_block", data))
    actions.append(packet(6, "set_command_minecart", varint(0) + text("say hi") + b"\1", target="cart"))
    actions += commands(8, "setblock 5 -59 5 redstone_block", "setblock 7 -59 5 redstone_block")
    cart = entity("cart", "command_block_minecart", [10.5, -60, 5.5], 5)
    return 20, actions, {"entities": [steve(client=True, game_mode="creative"), cart], "block_entities": True}


LOOT = [
    '{type:set_item,item:diamond_sword}', '{type:enchant_with_levels,levels:30,options:"#in_enchanting_table"}',
    '{type:enchant_randomly,options:"#in_enchanting_table",only_compatible:false}', '{type:set_enchantments,enchantments:{sharpness:{type:uniform,min:1,max:5}},add:true}',
    '{type:set_custom_data,tag:{a:1}}', '{type:set_components,components:{"minecraft:rarity":epic,"!minecraft:lore":{}}}',
    '{type:set_damage,damage:{type:uniform,min:0.2,max:0.7},add:false}', '{type:set_damage,damage:-0.1,add:true}',
    '{type:set_attributes,modifiers:[{id:"a:b",attribute:attack_damage,amount:{type:uniform,min:1,max:3},operation:add_value,slot:[mainhand,offhand]}],replace:false}',
    '{type:set_name,name:{selector:"@s"},entity:this,target:custom_name}', '{type:set_name,name:"x",target:item_name}',
    '{type:set_lore,lore:["a","b","c"],mode:append}', '{type:set_lore,lore:["i"],mode:insert,offset:1}',
    '{type:set_lore,lore:["r","s"],mode:replace_section,offset:1,size:2}', '{type:set_lore,lore:["z",{selector:"@s"}],mode:replace_all,entity:this}',
    '{type:toggle_tooltips,toggles:{"minecraft:enchantments":false}}', '{type:set_custom_model_data,floats:{values:[1,{type:uniform,min:0,max:1}],mode:append},flags:{values:[true],mode:replace_all},strings:{values:["s"],mode:append},colors:{values:[255],mode:append}}',
    '{type:limit_count,limit:{min:1,max:{type:uniform,min:1,max:2}}}', '{type:copy_name,source:this}',
    '{type:copy_custom_data,source:this,ops:[{source:"Pos[0]",target:x,op:replace},{source:"Pos",target:l,op:append},{source:"{}",target:m,op:merge}]}',
    '{type:copy_components,source:this,include:["minecraft:custom_name","minecraft:custom_data"]}',
    '{type:filtered,item_filter:{items:diamond_sword},on_pass:{type:set_count,count:1},on_fail:{type:discard}}',
    '{type:sequence,functions:[{type:set_item,item:shulker_box},{type:set_contents,component:container,entries:[{type:item,name:stick},{type:item,name:beef}]}]}',
    '{type:modify_contents,component:container,modifier:{type:furnace_smelt}}', '{type:set_loot_table,loot_table_id:"chests/simple_dungeon",seed:5}',
    '[{type:set_item,item:beef},{type:furnace_smelt},{type:set_count,count:2,add:true}]',
    '[{type:set_item,item:potion},{type:set_potion,id:swiftness},{type:set_random_potion,options:"#tradeable"},{type:set_random_potion}]',
    '[{type:set_item,item:leather_boots},{type:set_random_dyes,number_of_dyes:3}]', '[{type:set_item,item:goat_horn},{type:set_instrument,options:"#goat_horns"}]',
    '[{type:set_item,item:suspicious_stew},{type:set_stew_effect,effects:[{type:speed,duration:{type:uniform,min:5,max:9}}]}]',
    '[{type:set_item,item:player_head},{type:fill_player_head,entity:this}]', '[{type:set_item,item:white_banner},{type:set_banner_pattern,patterns:[{pattern:creeper,color:red}],append:true}]',
    '[{type:set_item,item:firework_star},{type:set_firework_explosion,shape:star,colors:[I;1,2],fade_colors:[I;3],trail:true,twinkle:false}]',
    '[{type:set_item,item:firework_rocket},{type:set_fireworks,explosions:{values:[{shape:burst}],mode:append},flight_duration:3}]',
    '[{type:set_item,item:written_book},{type:set_book_cover,title:"T",author:"A",generation:1},{type:set_written_book_pages,pages:["a",{selector:"@s"}],mode:append}]',
    '[{type:set_item,item:writable_book},{type:set_writable_book_pages,pages:["a","b"],mode:append},{type:set_writable_book_pages,pages:["c"],mode:insert,offset:1}]',
    '[{type:set_item,item:ominous_bottle},{type:set_ominous_bottle_amplifier,amplifier:{type:uniform,min:0,max:4}}]',
    '{type:apply_bonus,enchantment:fortune,formula:ore_drops}', '{type:enchanted_count_increase,enchantment:looting,count:2,limit:5}', '{type:explosion_decay}', '{type:copy_state,block:oak_log,properties:[axis]}',
    '[{type:set_item,item:map},{type:exploration_map,destination:"#on_treasure_maps",decoration:red_x,zoom:1,search_radius:2}]', '{type:discard}',
]  # fmt: skip


@situation
def loot_functions():
    actions = [
        *commands(
            1,
            "data merge entity steve {}",
            "item replace entity steve weapon.mainhand with diamond_sword[custom_name=n,lore=[l]]",
        )
    ]
    for i, function in enumerate(LOOT):
        actions += commands(
            2 + i,
            "item replace entity steve weapon.mainhand with stick 9"
            if i in (16, 25)
            else f"item modify entity steve weapon.mainhand {function}",
        )
        actions += commands(
            2 + i,
            f"loot give steve loot {{pools:[{{rolls:1,entries:[{{type:item,name:diamond_sword,modifier:{function}}}]}}]}}",
        )
        actions += commands(2 + i, f"item modify entity steve weapon.mainhand {function}") if i in (16, 25) else []
    more = {"entities": [steve(game_mode="survival")], "player_state": True, "feedback": True}
    return len(LOOT) + 5, actions, more


INTS = [
    "3", "{type:abs,input:-4}", "{type:avg,inputs:[1,4,8]}", "{type:binomial,n:9,p:0.4}", "{type:conditional,condition:{type:random_chance,chance:0.5},on_true:3,on_false:5}",
    "{type:constant,value:4}", "{type:sub,left:9,right:4}", "{type:from_float,input:3.7}", "{type:max,inputs:[2,5]}", "{type:min,inputs:[2,5]}", "{type:floor_mod,left:9,right:4}",
    "{type:floor_div,left:9,right:4}", "{type:mod,left:9,right:4}", "{type:div,left:9,right:4}", "{type:negate,input:-4}", "{type:pow,base:2,exponent:3}", "{type:mul,inputs:[2,3]}",
    "{type:score,target:{type:fixed,name:steve},score:obj}", "{type:score,target:this,score:obj,scale:2}", "{type:storage,storage:\"a:b\",path:n}", "{type:add,inputs:[2,3]}", "{type:uniform,min:2,max:9}",
    "{type:weighted_list,distribution:[{data:3,weight:2},{data:7,weight:1}]}", "{type:number_dispatcher,cases:[{condition:{type:random_chance,chance:0.3},value:2}],default:6}",
]  # fmt: skip


FLOATS = [
    "3.5", "{type:abs,input:-4}", "{type:avg,inputs:[1,4,8]}", "{type:ceil,input:3.2}", "{type:conditional,condition:{type:random_chance,chance:0.5},on_true:3,on_false:5}", "{type:constant,value:4}",
    "{type:cos,input:1}", "{type:sub,left:9,right:4}", "{type:floor,input:3.7}", "{type:from_int,input:4}", "{type:length,inputs:[3,4]}", "{type:max,inputs:[2,5]}", "{type:min,inputs:[2,5]}", "{type:mod,left:9.5,right:4}",
    "{type:negate,input:-4}", "{type:pow,base:2,exponent:3}", "{type:mul,inputs:[2,3]}", "{type:div,left:9,right:4}", "{type:round,input:3.5}", "{type:sin,input:1}", "{type:sqrt,input:9}", "{type:storage,storage:\"a:b\",path:n}",
    "{type:add,inputs:[2,3]}", "{type:truncate,input:3.7}", "{type:uniform,min:2,max:9}", "{type:weighted_list,distribution:[{data:3,weight:2},{data:7,weight:1}]}",
    "{type:number_dispatcher,cases:[{condition:{type:random_chance,chance:0.3},value:2}],default:6}",
]  # fmt: skip


@situation
def loot_numbers():
    actions = [
        *commands(
            1,
            "data merge storage a:b {n:7}",
            "scoreboard objectives add obj dummy",
            "scoreboard players set steve obj 6",
        )
    ]
    for i, number in enumerate(INTS):
        actions += commands(
            2 + i,
            f"loot give steve loot {{pools:[{{rolls:1,entries:[{{type:item,name:stick,modifier:{{type:set_count,count:{number}}}}}]}}]}}",
        )
        actions += commands(
            2 + i,
            f"execute if predicate {{type:int_value_check,value:{number},test:{{min:3,max:{{type:constant,value:6}}}}}} run setblock {i % 16} -60 {i // 16} stone",
        )
    for i, number in enumerate(FLOATS):
        actions += commands(
            30 + i,
            f"execute if predicate {{type:float_value_check,value:{number},test:{{min:3}}}} run setblock {i % 16} -60 {5 + i // 16} stone",
        )
        actions += commands(
            30 + i,
            f"loot give steve loot {{pools:[{{rolls:1,entries:[{{type:item,name:diamond_sword,modifier:{{type:set_damage,damage:{number}}}}}]}}]}}",
            "clear steve",
        )
    return (
        60,
        actions,
        {"entities": [steve(game_mode="survival")], "player_state": True, "feedback": True, "scores": True},
    )


PREDICATES = [
    "{type:inverted,term:{type:weather_check,raining:true}}", "{type:any_of,terms:[{type:random_chance,chance:0.2},{type:weather_check,thundering:false}]}",
    "{type:all_of,terms:[{type:random_chance,chance:0.9},{type:weather_check,thundering:false}]}", "{type:random_chance_with_enchanted_bonus,enchantment:looting,unenchanted_chance:0.5,enchanted_chance:{type:linear,base:0.5,per_level_above_first:0.1}}",
    "{type:killed_by_player}", "{type:entity_scores,entity:this,scores:{obj:{min:3}}}", "{type:match_tool,predicate:{items:stick}}", "{type:table_bonus,enchantment:fortune,chances:[0.5,0.6]}", "{type:survives_explosion}",
    "{type:damage_source_properties,predicate:{tags:[{id:\"#is_fire\",expected:true}]}}", "{type:location_check,offsetY:-1,predicate:{block:{blocks:grass_block},light:{light:{min:0}},dimension:overworld,biomes:plains,can_see_sky:false,smokey:false}}",
    "{type:location_check,offsetX:1,predicate:{position:{x:{min:0,max:20},y:-60},fluid:{fluids:water}}}", "{type:time_check,value:{min:0,max:9000},period:24000,clock:overworld}", "{type:enchantment_active_check,active:true}",
    "{type:environment_attribute_check,attribute:\"gameplay/water_evaporates\",value:false}", "{type:match_block,predicate:{blocks:stone}}",
    "{type:entity_properties,entity:this,predicate:{entity_type:player,flags:{is_sneaking:false,is_on_ground:true,is_sprinting:false,is_swimming:false,is_flying:false,is_baby:false,is_on_fire:false}}}",
    "{type:entity_properties,entity:this,predicate:{effects:{speed:{amplifier:{min:0},duration:{min:1},visible:true}},equipment:{mainhand:{items:stick,count:{min:1}}},location:{dimension:overworld}}}",
    "{type:entity_properties,entity:this,predicate:{movement:{x:0,y:{max:1},speed:{max:1},horizontal_speed:{max:1},vertical_speed:{max:1},fall_distance:{max:1}},periodic_tick:2,team:red,entity_tags:{none_of:[x]},nbt:\"{OnGround:1b}\"}}",
    "{type:entity_properties,entity:this,predicate:{stepping_on:{block:{blocks:grass_block}},movement_affected_by:{block:{blocks:stone}},distance:{absolute:{max:5}},vehicle:{entity_type:pig},passenger:{entity_type:pig},targeted_entity:{entity_type:cow}}}",
    "{type:entity_properties,entity:this,predicate:{slots:{\"container.*\":{items:stick},\"armor.*\":{items:stone}},\"type_specific/player\":{level:{min:0},gamemode:[survival],food:{level:{min:3}},looking_at:{entity_type:cow},input:{forward:false}}}}",
    "{type:entity_properties,entity:this,predicate:{\"type_specific/player\":{stats:[{type:custom,stat:jump,value:{min:0}}],recipes:{stick:false},advancements:{\"story/root\":false,\"story/iron_tools\":{iron_pickaxe:false}}}}}",
    "{type:entity_properties,entity:this,predicate:{components:{\"minecraft:custom_name\":\"x\"},predicates:{\"minecraft:custom_data\":{a:1}}}}",
]  # fmt: skip


@situation
def loot_predicates():
    actions = commands(
        1,
        "scoreboard objectives add obj dummy",
        "scoreboard players set steve obj 6",
        "team add red",
        "team join red steve",
        "effect give steve speed 100",
        "item replace entity steve weapon.mainhand with stick 3",
    )
    for i, predicate in enumerate(PREDICATES):
        actions += commands(
            2 + i, f"execute as steve at @s if predicate {predicate} run setblock {i % 16} -60 {i // 16} stone"
        )
        actions += commands(
            2 + i,
            f"loot give steve loot {{pools:[{{rolls:1,entries:[{{type:alternatives,children:[{{type:item,name:stick,condition:{predicate}}},{{type:item,name:beef}}]}}]}}]}}",
        )
    return (
        len(PREDICATES) + 5,
        actions,
        {"entities": [steve(game_mode="survival")], "player_state": True, "feedback": True},
    )


@situation
def loot_entries():
    pool = lambda *entries: f"loot give steve loot {{pools:[{{rolls:2,bonus_rolls:1,entries:[{','.join(entries)}]}}]}}"
    item = lambda name, **more: f"{{type:item,name:{name}{''.join(f',{k}:{v}' for k, v in more.items())}}}"
    never = "{type:random_chance,chance:0}"
    lines = [
        pool(item("stick", weight=3, quality=1), item("beef", weight=2), "{type:empty}"),
        pool('{type:tag,items:"#planks",expand:true}'),
        pool('{type:tag,items:"#wool",expand:false}'),
    ]
    lines += [
        pool(f"{{type:sequence,children:[{item('stick')},{item('beef', condition=never)},{item('stone')}]}}"),
        pool(f"{{type:group,children:[{item('stick')},{item('beef')}]}}"),
    ]
    lines += [
        pool('{type:loot_table,value:"chests/simple_dungeon"}'),
        pool(f"{{type:loot_table,value:{{pools:[{{rolls:1,entries:[{item('egg')}]}}]}}}}"),
        pool("{type:dynamic,name:sherds}"),
    ]
    lines += [
        pool('{type:slots,slot_source:{type:slot_range,source:this,slots:"container.*"}}'),
        pool(
            '{type:slots,slot_source:{type:limit_slots,limit:1,slot_source:{type:slot_range,source:this,slots:"container.*"}}}'
        ),
    ]
    lines += [
        pool(
            '{type:slots,slot_source:{type:filtered,item_filter:{items:stick},slot_source:{type:slot_range,source:this,slots:"container.*"}}}'
        ),
        pool(
            '{type:slots,slot_source:{type:contents,component:container,slot_source:{type:slot_range,source:this,slots:"container.*"}}}'
        ),
    ]
    lines += [
        "loot insert 8 -60 10 loot chests/end_city_treasure",
        "loot spawn 8 -58 8 kill $cow",
        "loot replace entity steve hotbar.0 3 loot chests/simple_dungeon",
        "loot give steve fish gameplay/fishing 8 -60 8 mainhand",
        "loot give steve mine 8 -60 10 iron_axe",
    ]
    actions = [
        *commands(1, "setblock 8 -60 10 chest", "give steve shulker_box[container=[{slot:3,item:{id:stone,count:3}}]]"),
        *(command(2 + i, line) for i, line in enumerate(lines)),
    ]
    return (
        30,
        actions,
        {
            "entities": [steve(game_mode="survival"), mob("cow", 4, 4, 5)],
            "player_state": True,
            "feedback": True,
            "block_entities": True,
        },
    )


@situation
def allies_and_teams():
    lines = [
        "team add red",
        "team modify red friendlyFire false",
        "team modify red collisionRule never",
        "team join red steve",
        "team join red alex",
        "team join red $wolf",
        "team modify red deathMessageVisibility hideForOtherTeams",
        "team add blue",
        "team join blue $cow",
    ]
    actions = [
        *commands(1, *lines),
        *hits(5, "alex"),
        *hits(8, "wolf"),
        *hits(11, "cow"),
        *commands(15, "team modify red friendlyFire true"),
        *hits(30, "alex"),
    ]
    actions += [
        *commands(40, "damage alex 100 player_attack by steve", "team leave alex"),
        *commands(50, "team remove red", "kill steve"),
    ]
    entities = [
        steve(client=True, game_mode="survival"),
        alex((8.5, -60, 10.5), client=True, game_mode="survival"),
        mob("wolf", 6, 9, 5),
        mob("cow", 10, 9, 6),
    ]
    return 80, actions, {"entities": entities, "player_state": True, "scores": True}


@situation
def scores_of_every_kind():
    kinds = [
        "dummy",
        "trigger",
        "deathCount",
        "playerKillCount",
        "totalKillCount",
        "health",
        "xp",
        "level",
        "food",
        "air",
        "armor",
        "teamkill.red",
        "killedByTeam.red",
        "minecraft.custom:minecraft.jump",
        "minecraft.killed:minecraft.cow",
        "minecraft.used:minecraft.stick",
        "minecraft.mined:minecraft.stone",
        "minecraft.dropped:minecraft.stick",
        "minecraft.picked_up:minecraft.stick",
        "minecraft.crafted:minecraft.stick",
    ]
    lines = [f"scoreboard objectives add o{i} {kind}" for i, kind in enumerate(kinds)]
    lines += [
        "team add red",
        "team join red alex",
        "scoreboard objectives setdisplay sidebar o0",
        "scoreboard objectives setdisplay below_name o5",
        "scoreboard objectives modify o0 rendertype hearts",
        "scoreboard objectives modify o0 numberformat fixed x",
        "scoreboard objectives modify o0 displayname y",
        "scoreboard players enable steve o1",
    ]
    actions = [
        *commands(1, *lines),
        *commands(
            3,
            "trigger o1 add 3",
            "execute as steve run trigger o1 set 5",
            "scoreboard players set steve o0 5",
            "scoreboard players operation steve o0 *= steve o0",
            "scoreboard players operation steve o0 >< steve o1",
            "scoreboard players display name steve o0 z",
            "scoreboard players display numberformat steve o0 blank",
        ),
    ]
    actions += [
        *commands(
            5,
            "experience add steve 100",
            "damage steve 5 generic",
            "damage $cow 100 player_attack by steve",
            "damage alex 100 player_attack by steve",
            "item replace entity steve armor.head with iron_helmet",
            "summon item 8 -60 8 {Item:{id:stick,count:2}}",
        )
    ]
    actions += [
        *commands(
            20,
            "scoreboard players list",
            "scoreboard players list steve",
            "scoreboard objectives list",
            "scoreboard players reset steve o0",
            "scoreboard players reset steve",
            "scoreboard objectives remove o1",
            "kill steve",
        )
    ]
    entities = [
        steve(client=True, game_mode="survival"),
        alex((8.5, -60, 10.5), client=True, game_mode="survival"),
        mob("cow", 10, 9, 6),
    ]
    return 40, actions, {"entities": entities, "player_state": True, "scores": True, "feedback": True}


@situation
def functions():
    pigs = [mob("pig", 3, 12, 3, no_ai=True), mob("pig", 12, 12, 4, "other", no_ai=True)]
    run = "function parity:"
    actions = commands(
        2,
        f"{run}mark",
        f"{run}place with storage parity:args block",
        f'{run}place {{x: 6, y: -60, z: 4, block: "minecraft:iron_block"}}',
        f'{run}place {{x: 6, y: -60, z: 4, block: "minecraft:iron_block"}}',
        f"{run}place {{x: 6}}",
        f"{run}place",
        f'{run}numbers {{byte: 1b, short: 2s, int: 3, long: 4L, float: 1.5f, double: 0.25d, text: "a b", list: [1, 2]}}',
        "data get storage parity:out list",
    )
    returning = ["returns_five", "fails", "returns_a_command", "returns_a_function", "returns_a_tag"]
    returning += ["returns_a_macro", "returns_for_each", "counts_down", "at_each", "missing"]
    actions += commands(3, "scoreboard players set count parity 5", *(f"{run}{name}" for name in returning))
    for index, name in enumerate(returning):
        actions += commands(
            5,
            "scoreboard players set count parity 5",
            f"execute store result score {name} parity store success score {name}_ran parity run {run}{name}",
            f"execute if function parity:{name} run setblock {index} -60 14 stone",
        )
    actions += commands(6, "function #parity:several", "function #parity:none", "function #parity:missing")
    actions += commands(6, "execute if function #parity:several run setblock 14 -60 14 stone", "return 1")
    actions += commands(
        7,
        "schedule function parity:mark 5t",
        "schedule function parity:mark 8t append",
        "schedule function parity:mark 0t",
        "schedule function #parity:several 1s replace",
        "schedule function parity:place 2t",
        "schedule function parity:tick 1d",
        "schedule clear parity:tick",
        "schedule clear parity:tick",
    )
    actions += commands(9, "datapack list", "datapack list enabled", "scoreboard players get ticks parity")
    actions += commands(20, 'datapack disable "file/parity"', "function parity:mark")
    return packed(actions, 40, entities=pigs)


@situation
def advancements_of_a_pack():
    actions = commands(2, "advancement grant steve only parity:rewards", "advancement grant steve only parity:rewards")
    actions += commands(
        4, "give steve sand", "execute as steve run advancement revoke @s only parity:either holds_sand"
    )
    actions += commands(6, "give steve dirt", "advancement grant steve only parity:either never")
    ways = ["everything", "only parity:either", "through parity:rewards", "from parity:root", "until parity:either"]
    ways += ["only parity:either holds_dirt", "only parity:either unknown"]
    for index, way in enumerate(ways):
        actions += commands(8 + index, f"advancement revoke steve {way}", f"advancement revoke steve {way}")
        actions += commands(8 + index, f"advancement grant steve {way}", f"advancement grant steve {way}")
    actions += commands(20, "execute if entity @a[advancements={parity:rewards=true}] run setblock 1 -60 1 stone")
    chosen = "advancements={parity:either={never=true,holds_dirt=false}}"
    actions += commands(20, f"execute if entity @a[{chosen}] run setblock 2 -60 1 stone")
    return packed(actions, 25, entities=[steve(game_mode="survival")], player_state=True)
