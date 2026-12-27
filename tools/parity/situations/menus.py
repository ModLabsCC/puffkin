"""Menus, with the clicks and packets of a client."""

from generate import GROUND, PICK_UP, click, packet, steve, varint

from .common import FENCE, button, commands, held, hits, interacted, mob, quick, situation, text, used_on


@situation
def recipe_book():
    inventory = [[9, "minecraft:oak_log", 20], [10, "minecraft:stick", 20], [11, "minecraft:cobblestone", 40]]
    inventory += [[12, "minecraft:iron_ingot", 30], [13, "minecraft:oak_planks", 40]]
    actions = [*commands(1, "recipe give steve *"), used_on(2, [8, -60, 10], face="north")]
    # Numbers of recipes for this menu: vanilla throws on any other. Acacia, iron, oak, stone.
    recipes = [*range(19), *range(784, 811), *range(1016, 1031), *range(1499, 1517)]
    for i, recipe in enumerate(recipes * 2):
        actions.append(packet(3 + i // 4, "place_recipe", varint(1) + varint(recipe) + bytes([i // len(recipes)])))
    more = {
        "setup": [*GROUND, {"op": "set", "pos": [8, -60, 10], "block": "minecraft:crafting_table"}],
        "player_state": True,
    }
    return 50, actions, {**more, "entities": [steve(client=True, game_mode="survival", inventory=inventory)]}


def moved(tick, slots, *moves):
    """Puts what is at a place of the hotbar into a slot of the open menu, which has this many of its own."""
    clicks = [slot for hotbar, slot in moves for slot in (slots + 27 + hotbar, slot)]
    return [click(tick + i, 1, slot, 0, PICK_UP) for i, slot in enumerate(clicks)]


def workshop(block, actions, *extra, **more):
    build = commands(1, f"setblock 8 -60 10 {block}", "experience add steve 60 levels", *extra)
    entities = [steve(client=True, game_mode="survival"), *more.pop("entities", [])]
    more = {"entities": entities, "player_state": True, "block_entities": True, **more}
    actions = [*build, used_on(3, [8, -60, 10], face="north"), *actions]
    return max(action["tick"] for action in actions) + 5, actions, more


@situation
def stonecutting():
    actions = [
        *held(1, "stone 40", "sandstone 9", "stick"),
        *moved(5, 2, (0, 0)),
        button(8, 2),
        click(9, 1, 1, 0, PICK_UP),
    ]
    actions += [click(10, 1, 5, 0, PICK_UP), button(11, 5), *quick(12, 1), *quick(14, 0, 30, 1, 31, 5)]
    return workshop("stonecutter", actions)


@situation
def smithing():
    items = [
        "netherite_upgrade_smithing_template 9",
        "diamond_sword[damage=9,enchantments={sharpness:3}]",
        "netherite_ingot 9",
    ]
    items += [
        "coast_armor_trim_smithing_template 9",
        "iron_chestplate[enchantments={protection:2}]",
        "diamond 9",
        "gold_ingot 9",
    ]
    actions = [
        *held(1, *items),
        *moved(5, 4, (0, 0), (1, 1), (2, 2)),
        click(12, 1, 3, 0, PICK_UP),
        click(13, 1, 5, 0, PICK_UP),
    ]
    actions += [
        *quick(15, 0, 1, 2),
        *quick(20, 34, 35, 36),
        *quick(24, 3),
        *quick(26, 0, 2),
        *quick(30, 34, 4, 37),
        *quick(34, 3),
    ]
    return workshop("smithing_table", actions)


@situation
def anvil():
    items = ["iron_sword[damage=200]", "iron_ingot 9", "diamond_sword[enchantments={sharpness:3},damage=300]"]
    items += [
        "diamond_sword[enchantments={sharpness:3,looting:2},damage=900]",
        "enchanted_book[stored_enchantments={sharpness:5,smite:2}]",
    ]
    items += ["stone 9", "name_tag 3"]
    actions = [*held(1, *items), *moved(5, 3, (0, 0), (1, 1)), packet(9, "rename_item", text("Blade")), *quick(10, 2)]
    actions += [*quick(12, 1, 0), *moved(15, 3, (2, 0), (3, 1)), *quick(20, 2), *quick(22, 0, 1)]
    actions += [packet(25, "rename_item", text("")), *moved(26, 3, (4, 1), (6, 0)), *quick(31, 1, 0)]
    actions += [*quick(34, 36), packet(35, "rename_item", text("Tag")), *quick(36, 2), *quick(38, 35, 2)]
    return workshop("damaged_anvil", actions)


@situation
def grindstone():
    items = [
        "iron_sword[damage=200,enchantments={sharpness:3}]",
        "iron_sword[damage=100,enchantments={vanishing_curse:1}]",
    ]
    items += ["enchanted_book[stored_enchantments={sharpness:5,smite:2}]", "bow[enchantments={power:3}]", "stick"]
    actions = [
        *held(1, *items),
        *moved(5, 3, (0, 0), (1, 1)),
        *quick(10, 2),
        *moved(12, 3, (2, 0)),
        click(15, 1, 2, 0, PICK_UP),
    ]
    actions += [click(16, 1, 5, 0, PICK_UP), *quick(18, 33, 2, 34, 0)]
    return workshop("grindstone", actions)


@situation
def enchanting():
    shelves = ["fill 6 -60 8 10 -59 12 bookshelf", "fill 7 -60 8 9 -59 11 air", "setblock 8 -60 10 enchanting_table"]
    actions = [
        *held(1, "diamond_sword", "lapis_lazuli 60", "book 5", "golden_boots", "bow"),
        *moved(5, 2, (0, 0), (1, 1)),
    ]
    actions += [
        button(10, 2),
        *quick(12, 0, 2),
        *moved(15, 2, (2, 0)),
        button(19, 1),
        *quick(20, 0),
        *quick(22, 32),
        button(24, 0),
    ]
    actions += [*quick(26, 0, 1, 33, 30)]
    return workshop("enchanting_table", actions, *shelves)


@situation
def brewing():
    items = ["potion[potion_contents=water] 1", "potion[potion_contents=awkward] 1", "nether_wart 9", "blaze_powder 9"]
    items += ["splash_potion[potion_contents=healing] 1", "gunpowder 9", "dragon_breath 9", "redstone 9", "stick"]
    actions = [
        *held(1, *items),
        *quick(5, 32, 33, 36, 35, 34),
        *quick(420, 0, 3),
        *quick(425, 37, 4),
        *quick(840, 0, 1, 2, 3, 4, 40),
    ]
    actions += commands(845, "item replace block 8 -60 10 container.0 with potion[potion_contents=swiftness]")
    actions += commands(
        846,
        "item replace block 8 -60 10 container.3 with redstone",
        "item replace block 8 -60 10 container.4 with blaze_powder",
    )
    return workshop("brewing_stand", [*actions, *commands(1260, "setblock 8 -60 10 air destroy")])


@situation
def crafting():
    actions = held(
        1, "oak_planks 60", "stick 60", "iron_ingot 60", "diamond_pickaxe[damage=50]", "diamond_pickaxe[damage=90]"
    )
    actions += [click(5, 1, 37, 0, PICK_UP), *(click(6 + i, 1, slot, 1, PICK_UP) for i, slot in enumerate((1, 2, 3)))]
    actions += [
        click(9, 1, 37, 0, PICK_UP),
        click(10, 1, 38, 0, PICK_UP),
        click(11, 1, 5, 1, PICK_UP),
        click(12, 1, 8, 1, PICK_UP),
    ]
    actions += [
        click(13, 1, 38, 0, PICK_UP),
        click(14, 1, 0, 0, PICK_UP),
        click(15, 1, 12, 0, PICK_UP),
        *quick(17, 1, 2, 3, 5, 8),
    ]
    actions += [
        *moved(24, 10, (0, 1)),
        *quick(27, 0),
        *quick(29, 1),
        *moved(31, 10, (3, 1), (4, 2)),
        *quick(36, 0),
        *quick(38, 10, 37),
    ]
    return workshop("crafting_table", actions)


@situation
def inventory_moves():
    items = ["iron_helmet", "elytra", "shield", "oak_log 9", "carved_pumpkin", "stone 9", "wolf_armor", "iron_boots"]
    actions = [*held(1, *items), *quick(3, *range(36, 44), menu=0), *quick(12, 5, 6, 8, 45, 9, 10, 11, menu=0)]
    actions += commands(20, "clear steve", "item replace entity steve hotbar.0 with oak_log 20")
    actions += [click(22, 0, 36, 0, PICK_UP), click(23, 0, 1, 0, PICK_UP), *quick(24, 0, menu=0), *quick(26, 1, menu=0)]
    return 40, actions, {"entities": [steve(client=True, game_mode="survival")], "player_state": True}


@situation
def trading():
    offers = (
        "{Recipes:[{buy:{id:emerald,count:3},sell:{id:bread,count:6},maxUses:2,xp:9,rewardExp:1b,priceMultiplier:0.05f}"
    )
    offers += ",{buy:{id:wheat,count:20},buyB:{id:stick,count:1},sell:{id:emerald,count:1},maxUses:12,xp:2,rewardExp:1b,demand:5}]}"
    data = f"{{VillagerData:{{profession:farmer,level:1,type:plains}},Xp:5,Offers:{offers}}}"
    actions = [
        *commands(1, f"data merge entity $farmer {data}"),
        *held(1, "emerald 30", "wheat 60", "stick 9"),
        interacted(3, "farmer"),
    ]
    actions += [
        packet(5, "select_trade", varint(0)),
        click(6, 1, 2, 0, PICK_UP),
        click(7, 1, 3, 0, PICK_UP),
        *quick(8, 2, 0),
    ]
    actions += [
        packet(11, "select_trade", varint(1)),
        *quick(12, 2, 1, 30, 31, 4, 32),
        packet(20, "container_close", b"\1"),
    ]
    actions += [
        *commands(100, "effect give steve hero_of_the_village 90 1"),
        interacted(102, "farmer"),
        *hits(110, "farmer"),
    ]
    more = {
        "entities": [steve(client=True, game_mode="survival"), mob("villager", 8, 10, 9, "farmer")],
        "player_state": True,
    }
    return 200, actions, {**more, "setup": [*GROUND, *FENCE]}
