"""Read how items lie in a hand, a frame and so on from the models of the official client."""

import json
import zipfile
from pathlib import PurePosixPath as Path

# The names are those of ItemDisplayContext
CONTEXTS = (
    "thirdperson_lefthand",
    "thirdperson_righthand",
    "firstperson_lefthand",
    "firstperson_righthand",
    "head",
    "gui",
    "ground",
    "fixed",
    "on_shelf",
)
ASSETS = "assets/minecraft/"


def path(name):
    return name.removeprefix("minecraft:")


class Models:
    def __init__(self, jar):
        self.jar = jar
        self.chains = {}

    def read(self, name):
        return json.loads(self.jar.read(f"{ASSETS}{name}.json"))

    def chain(self, name):
        """Return the model and its parents, each with the poses it has."""
        name = path(name)
        if name not in self.chains:
            if name.startswith("builtin/"):
                self.chains[name] = [(name, {})]
            else:
                model = self.read(f"models/{name}")
                parents = self.chain(model["parent"]) if "parent" in model else []
                poses = dict(parents[0][1]) if parents else {}
                poses |= {
                    context: {
                        "translation": pose.get("translation", [0, 0, 0]),
                        "rotation": pose.get("rotation", [0, 0, 0]),
                        "scale": pose.get("scale", [1, 1, 1]),
                    }
                    for context, pose in model.get("display", {}).items()
                }
                self.chains[name] = [(name, poses), *parents]
        return self.chains[name]


def shown_model(definition, context):
    """Return the model of an item that nobody uses and that has no special data."""
    kind = path(definition["type"])
    if kind == "model":
        return definition["model"]
    if kind == "special":
        return definition["base"]
    if kind == "composite":
        return shown_model(definition["models"][0], context)
    if kind == "condition":
        return shown_model(definition["on_false"], context)
    if kind == "select" and path(definition["property"]) == "display_context":
        for case in definition["cases"]:
            if context in case["when"]:
                return shown_model(case["model"], context)
    if kind in ("select", "range_dispatch"):
        cases = definition.get("cases") or definition.get("entries")
        return shown_model(definition.get("fallback") or cases[0]["model"], context)
    return None


def poses_of(definition, models):
    poses = {}
    for context in CONTEXTS:
        model = shown_model(definition, context)
        found = models.chain(model)[0][1] if model else {}
        hand = context.removesuffix("_lefthand") + "_righthand"
        if context in found:
            poses[context] = found[context]
        elif context.endswith("_lefthand") and hand in found:
            poses[context] = found[hand]
    return poses


def state_of(item, model, models):
    """Return the state of a block that looks like its item, which isn't always the default."""
    try:
        variants = models.read(f"blockstates/{item}").get("variants", {})
    except KeyError:
        return None
    for key, variant in variants.items():
        for choice in variant if isinstance(variant, list) else [variant]:
            if choice["model"] == model and not choice.keys() & {"x", "y", "z"}:
                return dict(entry.split("=") for entry in key.split(",") if entry)
    return None


def extract(client):
    poses = {}
    items = {}
    with zipfile.ZipFile(client) as jar:
        models = Models(jar)
        files = [Path(name) for name in jar.namelist() if name.endswith(".json")]
        folder = Path(ASSETS, "items")
        for item in sorted(file.stem for file in files if file.parent == folder):
            definition = models.read(f"items/{item}")["model"]
            model = shown_model(definition, "none")
            if model is None:
                continue
            chain = models.chain(model)
            parents = [name for name, _ in chain]
            if "builtin/generated" not in parents:
                held = "block"
            else:
                held = "tool" if "item/handheld" in parents else "flat"

            pose = poses_of(definition, models)
            same = [name for name, _ in chain if poses.get(name, pose) == pose]
            # The last parent that has all of it
            name = next(
                (n for n in reversed(same) if dict(chain)[n] == chain[0][1]), item
            )
            poses[name] = pose
            items[item] = {"held": held, "pose": name}
            if state := state_of(item, model, models):
                items[item]["state"] = state
    return {"poses": poses, "items": items}
