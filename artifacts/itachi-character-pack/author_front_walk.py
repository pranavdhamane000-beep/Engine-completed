"""Register front walk cels and author their timing in an engine project."""

import copy
import json
import math
import shutil
import subprocess
import sys
from fractions import Fraction
from pathlib import Path
from uuid import NAMESPACE_URL, uuid5

import numpy as np
from PIL import Image, PngImagePlugin

from author_review import CAMERA, PROJECT, ROOT, track, write


WALK = ROOT / "front-walk"
CELS = WALK / "cels"
FRAMES = 96
GALLERY_FRAMES = 60
BEATS = (
    "left_contact", "left_load", "right_passing", "right_reach",
    "right_contact", "right_load", "left_passing", "left_reach",
)
WIDTH, HEIGHT = 720, 960
BASE = PROJECT / "itachi-base.anim.json"
HASHER = Path("D:/spare/anim_engine_target/debug/blake3_hash.exe")
SHADOW = Path("D:/spare/itachi_side_action/source/ground_shadow.png")
IDENTITY = dict(translation_x=0.0, translation_y=0.0, rotation=0.0, scale_x=1.0, scale_y=1.0)


def uid(name):
    return str(uuid5(NAMESPACE_URL, f"itachi-supplied-layer-pack/front-walk/{name}"))


def save_cel(path, raw):
    # Keep source pixels and alpha. Zero RGB only where alpha is exactly zero.
    rgba = np.array(raw.convert("RGBA"))
    rgba[rgba[:, :, 3] == 0, :3] = 0
    chunks = PngImagePlugin.PngInfo()
    chunks.add(b"sRGB", b"\x00")
    Image.fromarray(rgba).save(path, pnginfo=chunks)


def manifest_asset(path, name):
    digest = subprocess.check_output([str(HASHER), str(path)], text=True).split()[0]
    if len(digest) != 64:
        raise ValueError(f"Invalid content hash for {path}")
    destination = WALK / "assets" / "objects" / digest[:2] / digest[2:4] / digest
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(path, destination)
    key = uid(name)
    return key, dict(asset_id=key, content_hash=digest, byte_length=path.stat().st_size,
                     kind="Image", importer_version=1, dependencies=[], display_name=name)


def render_project(sprite_sheet):
    CELS.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(sprite_sheet, WALK / "source-walk-sheet.png")
    sheet = Image.open(WALK / "source-walk-sheet.png")
    if sheet.size != (1536, 1024) or sheet.mode != "RGBA":
        raise ValueError("Expected the original 1536×1024 transparent sprite sheet")

    records, entries = {}, {}
    # Fixed registration across all cels. The largest occupied cell fits
    # within these bounds at full opacity, including both sandals.
    left, top, right, bottom = (96, 18, 292, 487)
    for i, name in enumerate(BEATS):
        col, row = i % 4, i // 4
        x, y = col * 384, row * 512
        cel = sheet.crop((x + left, y + top, x + right, y + bottom))
        alpha = np.array(cel.getchannel("A"))
        if np.count_nonzero(alpha >= 128) < 40000:
            raise ValueError(f"Pose {name} is incomplete")
        path = CELS / f"{i + 1:02d}-{name}.png"
        save_cel(path, cel)
        asset, record = manifest_asset(path, f"front_walk/{path.name}")
        records[asset] = record
        entries[str(i)] = {"name": name, "asset": asset, "delta": IDENTITY}

    shadow_path = CELS / "ground-shadow.png"
    save_cel(shadow_path, Image.open(SHADOW))
    shadow_asset, shadow_record = manifest_asset(shadow_path, "front_walk/ground-shadow.png")
    records[shadow_asset] = shadow_record
    scene_id, actor, shadow = uid("scene"), uid("character"), uid("shadow")
    doc = json.loads(BASE.read_bytes())
    original = next(iter(doc["scenes"].values()))
    doc["project_id"] = uid("project")
    doc["assets"]["records"] = records
    doc["scenes"] = {scene_id: original}
    original["name"] = "Itachi | head-on walk"
    original["characters"] = {}
    original.pop("character_variants", None)
    original["cel_tables"] = {actor: {"entries": entries}}
    original["authored_cameras"] = {CAMERA: {
        "projection": "Orthographic", "ortho_height": "2/1", "near": .5, "far": 50.0,
        "keys": [{"at": {"frame": 0, "subframe": "0/1"}, "position": [0., 0., -10.],
                  "rotation": [0., 0., 0., 1.], "roll": 0., "fov_vertical": "45/1",
                  "easing": "Linear"}],
    }}

    def float_keys(values):
        # Per-frame samples make sway and approach independent of cel holds.
        result = track("Float", values[0], list(enumerate(values)))
        for key in result["keys"]:
            key["easing"] = "Linear"
        return result

    relative_scale, x_positions, y_positions = [], [], []
    shadow_x, shadow_y, shadow_w, shadow_h = [], [], [], []
    # Scale by the same amount in both axes. Derive the sprite center from
    # its foot row, so the feet and cast shadow meet as the actor approaches.
    scale_px = 1.70 / (bottom - top)
    sole_y = 473 - top
    y_from_center = sole_y - (bottom - top) / 2
    for frame in range(FRAMES):
        t = frame / (FRAMES - 1)
        phase = frame * math.tau / 24
        s = .80 + .20 * t
        ground = .66 + .174 * t
        sway = -math.sin(phase + math.pi / 6) * .019 * s
        bob = -(1 - math.cos(2 * phase)) * .0045 * s
        relative_scale.append(s)
        x_positions.append(sway)
        y_positions.append(ground - y_from_center * scale_px * s + bob)
        shadow_x.append(sway * .5)
        shadow_y.append(ground + .002)
        shadow_w.append(.23 * s)
        shadow_h.append(.065 * s)

    original["nodes"] = {
        CAMERA: dict(name="Head-on walk camera", parent=None, asset=None,
                     properties={"camera": track("Bool", True)}),
        shadow: dict(name="Ground contact shadow", parent=None, asset=shadow_asset,
                     properties={"translation_x": float_keys(shadow_x),
                                 "translation_y": float_keys(shadow_y),
                                 "scale_x": float_keys(shadow_w), "scale_y": float_keys(shadow_h),
                                 "z": track("Float", -1.0)}),
        actor: dict(name="Itachi | front walk cels", parent=None, asset=entries["0"]["asset"],
                    properties={"translation_x": float_keys(x_positions),
                                "translation_y": float_keys(y_positions),
                                "scale_x": float_keys([(right - left) * scale_px * s / 2
                                                        for s in relative_scale]),
                                "scale_y": float_keys([(bottom - top) * scale_px * s / 2
                                                        for s in relative_scale]),
                                "z": track("Float", 1.0),
                                "cel": track("Int", 0, [(i * 3, i % 8)
                                                       for i in range(FRAMES // 3)])}),
    }
    write(WALK / "itachi-front-walk.anim.json", doc)
    add_to_gallery(doc, original, actor, shadow)


def add_to_gallery(walk_doc, walk_scene, actor, shadow):
    gallery = json.loads((PROJECT / "itachi-rig-review.anim.json").read_bytes())
    scene = next(iter(gallery["scenes"].values()))
    owner, front = next(iter(scene["characters"].items()))
    scene["name"] = "Itachi | rig gallery and head-on walk"
    scene["nodes"][owner]["properties"]["visible"] = track(
        "Bool", True, [(GALLERY_FRAMES, False)],
    )
    for binding in [front, *scene["character_variants"][owner].values()]:
        for art in binding["bindings"]:
            scene["nodes"][art]["properties"]["visible"] = track(
                "Bool", True, [(GALLERY_FRAMES, False)],
            )
    for bone in front["bones"]:
        node = scene["nodes"][bone]
        if node["name"] == "joint:shin_l":
            node["properties"].pop("rotation", None)

    for node_id in (actor, shadow):
        node = copy.deepcopy(walk_scene["nodes"][node_id])
        for prop in node["properties"].values():
            for key in prop["keys"]:
                time = Fraction(key["time"]) + Fraction(GALLERY_FRAMES, 24)
                key["time"] = f"{time.numerator}/{time.denominator}"
        node["properties"]["visible"] = track("Bool", False, [(GALLERY_FRAMES, True)])
        scene["nodes"][node_id] = node
    scene["cel_tables"][actor] = walk_scene["cel_tables"][actor]

    for asset, record in walk_doc["assets"]["records"].items():
        digest = record["content_hash"]
        relative = Path("assets", "objects", digest[:2], digest[2:4], digest)
        destination = PROJECT / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(WALK / relative, destination)
        gallery["assets"]["records"][asset] = record
    write(PROJECT / "itachi-rig-review-v2.anim.json", gallery)


if __name__ == "__main__":
    render_project(Path(sys.argv[1]))
