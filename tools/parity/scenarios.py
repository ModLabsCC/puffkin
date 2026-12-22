"""Deterministic block fixtures. Every lane owns a separate ticking chunk."""

from random import Random


def place(tick, pos, block):
    return {"tick": tick, "pos": pos, "block": block}


def circuit(name, lane, kind, switches, *, length=10, stones=4, reverse=False):
    """Build the same input sequence for both engines. Tick zero is setup only."""
    watch = []
    actions = []
    power = [6, 1, 7]
    duration = 8

    if kind in ("activator_rail", "powered_rail"):
        for z in range(2, 2 + length):
            actions.append(place(0, [7, 0, z], "stone"))
            actions.append(place(0, [7, 1, z], kind))
            watch.append([7, 1, z])
        power[2] = 1 + length if reverse else 2
    elif kind == "hopper_chain":
        top = min(length, 12)
        watch = [[7, y, 7] for y in range(top, -1, -1)]
        for pos in reversed(watch) if reverse else watch:
            actions.append(place(0, pos, "barrel" if pos[1] in (0, top) else "hopper"))
        actions.append({"tick": 0, "pos": watch[0], "stones": stones})
        duration = 32
    elif kind == "hopper":
        watch = [[7, 2, 7], [7, 1, 7], [7, 0, 7]]
        for pos, block in zip(watch, ("barrel", "hopper", "barrel"), strict=True):
            actions.append(place(0, pos, block))
        actions.append({"tick": 0, "pos": watch[0], "stones": stones})
        duration = 24
    elif kind in ("repeater", "comparator"):
        power = [7, 1, 6]
        watch = [[7, 1, 7], [7, 1, 8]]
        actions.extend(
            [
                place(0, [7, 0, 7], "stone"),
                place(0, watch[0], kind),
                place(0, watch[1], "redstone_lamp"),
            ]
        )
    elif kind in ("piston", "sticky_piston"):
        watch = [[7, 1, 7], [7, 1, 6], [7, 1, 5]]
        actions.append(place(0, watch[0], kind))
    elif kind in ("copper_bulb", "oak_trapdoor", "oak_fence_gate"):
        watch = [[7, 1, 7]]
        actions.append(place(0, watch[0], kind))
    elif kind == "lamp":
        watch = [[7, 1, 7]]
        actions.append(place(0, watch[0], "redstone_lamp"))
    else:
        raise ValueError(f"unknown circuit {kind}")
    for i, t in enumerate(switches):
        actions.append(place(t, power, "air" if i % 2 else "redstone_block"))
    return {
        "name": name,
        "lane": lane,
        "ticks": switches[-1] + duration,
        "actions": actions,
        "watch": [*watch, power],
    }


def quick():
    return [
        circuit("lamp_delay", 0, "lamp", [1, 3]),
        circuit("activator_boundary", 1, "activator_rail", [1, 4]),
        circuit("powered_reverse", 2, "powered_rail", [2, 6], reverse=True),
        circuit("hopper_lock", 3, "hopper", [3, 10]),
        circuit("repeater_pulse", 4, "repeater", [1, 6]),
        circuit("lamp_repower", 5, "lamp", [1, 3, 5, 9]),
        circuit(
            "hopper_registration", 6, "hopper_chain", [1, 2, 3, 7], length=4, stones=5
        ),
        circuit(
            "hopper_reverse", 7, "hopper_chain", [2, 10, 14, 19], length=5, reverse=True
        ),
        circuit("sticky_piston", 8, "sticky_piston", [2, 10, 14, 19]),
        circuit("comparator", 9, "comparator", [2, 10]),
        circuit("bulb_toggle", 10, "copper_bulb", [1, 2, 3, 7]),
    ]


def randomized(seed, count):
    rng = Random(seed)
    kinds = [
        "hopper_chain",
        "comparator",
        "piston",
        "sticky_piston",
        "copper_bulb",
        "oak_trapdoor",
        "oak_fence_gate",
        "lamp",
        "hopper",
        "repeater",
        "powered_rail",
        "activator_rail",
    ]
    cases = []
    for lane in range(count):
        if lane % len(kinds) == 0:
            rng.shuffle(kinds)
        kind = kinds[lane % len(kinds)]
        tick = 0
        switches = []
        for _ in range(2 * rng.randint(1, 4)):
            tick += rng.randint(1, 10)
            switches.append(tick)
        cases.append(
            circuit(
                f"{kind}_{seed}_{lane}",
                lane,
                kind,
                switches,
                length=rng.randint(3, 12),
                stones=rng.randint(1, 32),
                reverse=rng.choice([True, False]),
            )
        )
    return cases
