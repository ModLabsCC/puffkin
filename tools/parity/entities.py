"""Inputs for saved entity data, targeting, hitboxes and interaction history."""

import math
import re
from random import Random

DISPLAY = [
    "start_interpolation",
    "transformation",
    "brightness",
    "shadow_radius",
    "shadow_strength",
    "width",
    "height",
    "view_range",
    "teleport_duration",
    "interpolation_duration",
    "billboard",
    "glow_color_override",
]
KEYS = {
    "text_display": [
        *DISPLAY,
        "text",
        "line_width",
        "background",
        "text_opacity",
        "shadow",
        "see_through",
        "default_background",
        "alignment",
    ],
    "item_display": [*DISPLAY, "item", "item_display"],
    "block_display": [*DISPLAY, "block_state"],
    "interaction": ["width", "height", "response"],
}


def example(name, kind, fields):
    return {"name": name, "kind": kind, "keys": KEYS[kind], "snbt": "{" + fields + "}"}


def fixtures():
    return [
        example(
            "literal",
            "text_display",
            'text:"Blazekin",line_width:84,alignment:"right",shadow:1b,see_through:1b,text_opacity:87b,background:131586,teleport_duration:6',
        ),
        example(
            "styled",
            "text_display",
            'text:{text:"Hello",color:"red",bold:1b},alignment:"left",default_background:1b,billboard:"center",view_range:3.5f',
        ),
        example(
            "diamond",
            "item_display",
            'item:{id:"minecraft:diamond",count:3},item_display:"fixed",width:2.5f,height:1.75f',
        ),
        example(
            "stack",
            "item_display",
            'item:{id:"minecraft:stone",count:32},item_display:"gui",interpolation_duration:12',
        ),
        example(
            "oak_log",
            "block_display",
            'block_state:{id:"minecraft:oak_log",properties:{axis:"x"}},billboard:"vertical",glow_color_override:123',
        ),
        example(
            "lit_lamp",
            "block_display",
            'block_state:{id:"minecraft:redstone_lamp",properties:{lit:"true"}},teleport_duration:120',
        ),
        example("stone", "block_display", 'block_state:"minecraft:stone"'),
        example(
            "single",
            "item_display",
            'item:{id:"minecraft:apple",count:1},item_display:"ground"',
        ),
        example(
            "transform",
            "block_display",
            'block_state:"minecraft:gold_block",brightness:{block:12,sky:3},shadow_radius:2.5f,shadow_strength:0.5f,start_interpolation:3,transformation:{translation:[1f,2f,-1f],scale:[0.5f,1.5f,2f],left_rotation:[0f,0f,0f,1f],right_rotation:[0f,0f,0f,1f]}',
        ),
        example("silent", "interaction", "width:0.5f,height:2.75f,response:0b"),
        example("responsive", "interaction", "width:3.0f,height:0.75f,response:1b"),
        *[example(kind + "_defaults", kind, "") for kind in KEYS],
    ]


def randomized_entities(seed, count):
    rng = Random(seed)
    cases = []
    for i in range(count):
        kind = list(KEYS)[i % len(KEYS)]
        fields = [
            f"width:{rng.randint(1, 24) / 4}f",
            f"height:{rng.randint(1, 24) / 4}f",
        ]
        if kind == "interaction":
            fields.append(f"response:{rng.randrange(2)}b")
        else:
            fields.append(f"teleport_duration:{rng.randint(-5, 70)}")
            fields.append(f"interpolation_duration:{rng.randint(1, 90)}")
        if kind == "text_display":
            fields.extend(
                [
                    f'text:"case {i}"',
                    f"line_width:{rng.randint(10, 250)}",
                    f"shadow:{rng.randrange(2)}b",
                    f"see_through:{rng.randrange(2)}b",
                ]
            )
        if kind == "item_display":
            mode = rng.choice(
                [
                    "gui",
                    "ground",
                    "head",
                    "fixed",
                    "firstperson_lefthand",
                    "thirdperson_righthand",
                ]
            )
            fields.extend(
                [
                    f'item:{{id:"minecraft:apple",count:{rng.randint(1, 64)}}}',
                    f'item_display:"{mode}"',
                ]
            )
        if kind == "block_display":
            axis = rng.choice("xyz")
            fields.append(
                f'block_state:{{id:"minecraft:birch_log",properties:{{axis:"{axis}"}}}}'
            )
        cases.append(example(f"{kind}_{seed}_{i}", kind, ",".join(fields)))
    return cases


def validate_cases(cases):
    if not isinstance(cases, list) or not 1 <= len(cases) <= 64:
        raise ValueError("expected 1 to 64 entity cases")
    names = set()
    for c in cases:
        if not (
            isinstance(c, dict)
            and set(c) == {"name", "kind", "keys", "snbt"}
            and isinstance(c["name"], str)
            and c["name"]
            and c["name"] not in names
            and isinstance(c["kind"], str)
            and c["kind"] in KEYS
            and c["keys"] == KEYS[c["kind"]]
            and isinstance(c["snbt"], str)
            and len(c["snbt"]) <= 4096
        ):
            raise ValueError("invalid entity scenario")
        names.add(c["name"])


def encoded_nbt(value):
    return (
        isinstance(value, str)
        and re.fullmatch(r"0a0000(?:[0-9a-f]{2})+00", value) is not None
    )


def validate_traces(cases, traces):
    if not isinstance(traces, list) or len(traces) != len(cases):
        raise ValueError("incomplete entity results")
    for case, trace in zip(cases, traces, strict=True):
        if not (
            isinstance(trace, dict)
            and trace.get("name") == case["name"]
            and trace.get("keys") == case["keys"]
            and encoded_nbt(trace.get("input"))
            and isinstance(trace.get("frames"), list)
            and len(trace["frames"]) == 3
        ):
            raise ValueError(f"invalid entity trace for {case['name']}")
        for frame in trace["frames"]:
            if not (
                isinstance(frame, dict)
                and encoded_nbt(frame.get("data"))
                and isinstance(frame.get("bounds"), list)
                and len(frame["bounds"]) == 3
                and all(
                    type(x) in (float, int) and 0 <= x <= 1e40 and math.isfinite(x)
                    for x in frame["bounds"]
                )
                and all(
                    type(frame.get(key)) is bool
                    for key in (
                        "attacked",
                        "interacted",
                        "pickable",
                        "projectile",
                        "pushable",
                    )
                )
            ):
                raise ValueError(f"invalid frame for {case['name']}")
