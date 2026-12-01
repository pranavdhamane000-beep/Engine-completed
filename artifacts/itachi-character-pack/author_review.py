"""Author a review timeline and independent single-rig references."""

import copy
import json
import math
from fractions import Fraction
from pathlib import Path

ROOT = Path(__file__).resolve().parent
PROJECT = ROOT / "project"
CAMERA = "33dafd14-7776-41ff-80ea-cc977776a49a"
RIG_NAMES = ("front", "rear_3q", "back", "closeup")
SWITCH_FRAMES = {"front": 0, "rear_3q": 12, "back": 24, "closeup": 36}


def write(path, data):
    path.write_text(json.dumps(data, separators=(",", ":")) + "\n", encoding="utf-8")


def track(kind, default, keys=()):
    result = {"default": {kind: default}, "keys": []}
    if keys and keys[0][0] > 0:
        keys = [(0, default), *keys]
    for frame, value in keys:
        time = Fraction(frame, 24)
        result["keys"].append({
            "time": f"{time.numerator}/{time.denominator}",
            "value": {kind: value}, "easing": "Step",
        })
    return result


def single_rig(doc, owner, rig):
    reference = copy.deepcopy(doc)
    scene = next(iter(reference["scenes"].values()))
    nodes = scene["nodes"]
    selected = {owner, CAMERA, *rig["bones"], *rig["bindings"]}
    scene["nodes"] = {key: node for key, node in nodes.items() if key in selected}
    scene["characters"] = {owner: copy.deepcopy(rig)}
    scene.pop("character_variants", None)
    scene["cel_tables"] = {key: v for key, v in scene["cel_tables"].items() if key in selected}
    scene["nodes"][owner]["properties"].pop("character_rig", None)
    return reference


def build():
    doc = json.loads((PROJECT / "itachi-base.anim.json").read_bytes())
    scene = next(iter(doc["scenes"].values()))
    owner, default = next(iter(scene["characters"].items()))
    bindings = [default, *scene["character_variants"][owner].values()]
    nodes = scene["nodes"]
    assets = doc["assets"]["records"]

    def rig_name(binding):
        art = next(iter(binding["bindings"]))
        return assets[nodes[art]["asset"]]["display_name"].split("/")[1]

    by_name = {rig_name(binding): binding for binding in bindings}
    assert set(by_name) == set(RIG_NAMES)
    scene["name"] = "Itachi | four-view rig and expression review"
    for name, binding in by_name.items():
        master = json.loads((ROOT / "pack" / "rigs" / name / "master_spec.json").read_bytes())
        permitted = {f"joint:{part}" for part in master["joint_limits"]}
        for bone_id, bone in binding["bones"].items():
            if nodes[bone_id]["name"] not in permitted:
                bone["limit"] = "Fixed"

    nodes[owner]["properties"]["character_rig"] = track(
        "Text", by_name["front"]["rig_id"],
        [(frame, by_name[name]["rig_id"]) for name, frame in SWITCH_FRAMES.items() if frame]
        + [(60, by_name["front"]["rig_id"])],
    )
    nodes[CAMERA] = {
        "name": "Rig review camera", "parent": None, "asset": None,
        "properties": {"camera": track("Bool", True)},
    }
    scene["authored_cameras"] = {CAMERA: {
        "projection": "Orthographic", "ortho_height": "2/1", "near": 0.5, "far": 50.0,
        "keys": [{
            "at": {"frame": 0, "subframe": "0/1"}, "position": [0.0, 0.0, -10.0],
            "rotation": [0.0, 0.0, 0.0, 1.0], "roll": 0.0,
            "fov_vertical": "45/1", "easing": "Linear",
        }],
    }}

    closeup_art = {nodes[node]["name"]: node for node in by_name["closeup"]["bindings"]}
    for name, timed_cels in {
        "eyes_neutral": [(42, "eyes_closed"), (48, "eyes_neutral")],
        "mouth_neutral": [(42, "mouth_clenched"), (48, "mouth_open"), (54, "mouth_neutral")],
    }.items():
        art = closeup_art[name]
        entries = {entry["name"]: int(index)
                   for index, entry in scene["cel_tables"][art]["entries"].items()}
        nodes[art]["properties"]["cel"] = track(
            "Int", entries[name], [(frame, entries[cel]) for frame, cel in timed_cels],
        )

    knee = next(node for node in by_name["front"]["bones"] if nodes[node]["name"] == "joint:shin_l")
    nodes[knee]["properties"]["rotation"] = track(
        "Float", 0.0, [(66, math.pi / 2), (72, 3 * math.pi / 4), (78, 0.0)],
    )
    write(PROJECT / "itachi-rig-review.anim.json", doc)
    for name in RIG_NAMES:
        write(PROJECT / f"reference-{name}.anim.json", single_rig(doc, owner, by_name[name]))


if __name__ == "__main__":
    build()
