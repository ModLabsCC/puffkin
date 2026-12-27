"""What the situations are written with.

Every function with `@situation` becomes the scenario `situation_<its name>`. It returns the number of
ticks, the actions and more fields of the scenario.
"""

import re
import struct
import uuid

from generate import GROUND, QUICK_MOVE, REGION, click, command, entity, packet, varint

SITUATIONS = {}
WIDE = [[-16, -63, -16], [31, -45, 31]]
FENCE = [
    {"op": "fill", "from": [0, -60, 0], "to": [15, -59, 0], "block": "minecraft:stone"},
    {"op": "fill", "from": [0, -60, 15], "to": [15, -59, 15], "block": "minecraft:stone"},
    {"op": "fill", "from": [0, -60, 0], "to": [0, -59, 15], "block": "minecraft:stone"},
    {"op": "fill", "from": [15, -60, 0], "to": [15, -59, 15], "block": "minecraft:stone"},
]


def add(name, ticks, actions, more):
    """In commands `$name` stands for the entity of the scenario with that name."""
    common = {"region": REGION, "tier": "bulk", "setup": GROUND, "level_rng": True, "entities": []}
    scenario = {**common, "ticks": ticks, "actions": actions, **more}
    # The UUIDs that the recorder and our replay give them.
    ids = {
        one["name"]: str(uuid.UUID(int=(0x5641_4E49_0000_0001 + index) << 64 | one["seed"]))
        for index, one in enumerate(scenario["entities"])
    }
    for action in actions:
        if action["op"] == "command":
            action["command"] = re.sub(r"\$(\w+)", lambda found: ids[found[1]], action["command"])
    SITUATIONS[f"situation_{name}"] = scenario


def situation(function):
    add(function.__name__, *function())
    return function


def commands(tick, *lines):
    return [command(tick, line) for line in lines]


def used(tick, item=None, **more):
    return {
        "tick": tick,
        "op": "use_item",
        "entity": "steve",
        **({"item": f"minecraft:{item}"} if item else {}),
        **more,
    }


def used_on(tick, pos, item=None, face="up", **more):
    return {**used(tick, item, **more), "op": "use", "pos": pos, "face": face}


def interacted(tick, target, item=None, **more):
    return {**used(tick, item, **more), "op": "interact", "target": target}


def mob(kind, x, z, seed=1, name=None, **more):
    return entity(name or kind, kind, [x + 0.5, -60, z + 0.5], seed, **more)


def text(value):
    data = value.encode()
    return varint(len(data)) + data


def place(x, y, z):
    return struct.pack(">Q", (x & 0x3FFFFFF) << 38 | (z & 0x3FFFFFF) << 12 | y & 0xFFF)


def hits(tick, *targets):
    return [{"tick": tick, "op": "attack_entity", "entity": "steve", "target": target} for target in targets]


def held(tick, *stacks):
    return commands(
        tick, *(f"item replace entity steve hotbar.{i} with {stack}" for i, stack in enumerate(stacks) if stack)
    )


def quick(tick, *slots, menu=1):
    return [click(tick + i, menu, slot, 0, QUICK_MOVE) for i, slot in enumerate(slots)]


def button(tick, number):
    return packet(tick, "container_button_click", varint(1) + varint(number))


def alex(pos, **more):
    return {**entity("alex", "player", list(pos), 2, **more)}


def le_float(value):
    return struct.pack(">f", value)


def packed(actions, ticks, **more):
    return ticks, actions, {"dimensions": True, "datapack": "parity", "feedback": True, **more}
