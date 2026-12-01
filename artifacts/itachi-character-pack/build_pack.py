"""Convert the supplied aligned layers to the engine character-pack format."""

import json
import math
import sys
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile

import numpy as np
from PIL import Image, PngImagePlugin


ROOT = Path(__file__).resolve().parent
PACK = ROOT / "pack"
VIEWPORT = [768, 1024]
VIEW_HEIGHT = 2.0
UPP = VIEW_HEIGHT / VIEWPORT[1]

# Pivot coordinates are master-canvas pixels. Limits are based on overlap
# sweeps of these exact layers. Unlisted joints are posed at rest in the
# review scene; in particular the rear hip artwork is hidden under the cloak.
FRONT = {
    "torso": (448, 580, -15, 15), "neck": (449, 303, -15, 15),
    "head": (449, 221, -25, 25), "pelvis": (449, 629),
    "upper_arm_l": (353, 342, -15, 20), "upper_arm_r": (543, 346, -20, 15),
    "forearm_l": (309, 481), "forearm_r": (590, 481),
    "hand_l": (289, 641, -35, 35), "hand_r": (607, 641, -35, 35),
    "thigh_l": (394, 713, -25, 25), "thigh_r": (500, 713, -25, 25),
    "shin_l": (378, 915, -135, 135), "shin_r": (518, 915, -135, 135),
    "foot_l": (368, 1091), "foot_r": (533, 1091),
    "collar_cloak_back": (449, 276), "cloak_skirt_l": (405, 689),
    "cloak_skirt_r": (488, 689), "hair_back": (447, 141), "hair_bangs": (449, 120),
}
REAR = {
    "torso": (465, 528, -15, 15), "neck": (456, 213, -15, 15),
    "head": (456, 186, -25, 25), "pelvis": (465, 620),
    "upper_arm_l": (347, 285), "upper_arm_r": (565, 310),
    "forearm_l": (299, 436), "forearm_r": (602, 437),
    "hand_l": (277, 596, -35, 35), "hand_r": (640, 606, -35, 35),
    "thigh_l": (392, 680), "thigh_r": (531, 694),
    "shin_l": (324, 923, -30, 60), "shin_r": (557, 949, -135, 135),
    "foot_l": (278, 1069), "foot_r": (562, 1090),
    "cloak_skirt": (465, 674), "ponytail": (413, 174),
}
BACK = {
    "torso": (450, 575, -20, 20), "neck": (448, 219, -15, 15),
    "head": (442, 191, -25, 40), "pelvis": (450, 641),
    "upper_arm_l": (359, 341, -25, 25), "upper_arm_r": (541, 340, -25, 40),
    "forearm_l": (322, 471), "forearm_r": (579, 471),
    "hand_l": (302, 621, -35, 35), "hand_r": (597, 621, -35, 35),
    "thigh_l": (388, 695), "thigh_r": (516, 695),
    "shin_l": (378, 978, -135, 135), "shin_r": (523, 972, -135, 135),
    "foot_l": (370, 1099, -25, 30), "foot_r": (534, 1097, -20, 25),
    "cloak_skirt": (450, 689), "ponytail": (450, 206),
}
BUST = {
    "shoulders_torso": (512, 881), "cloak_collar_back": (512, 762),
    "neck": (512, 753), "head_base": (512, 603), "hair_bangs": (512, 228),
    "eyes_neutral": (512, 384), "eyes_closed": (512, 384),
    "mouth_neutral": (516, 561), "mouth_clenched": (516, 561), "mouth_open": (516, 561),
}
RIGS = [
    ("front", "01_front_view", "Full-body front", FRONT, (449, 629), 1172, .74, 420),
    ("rear_3q", "02_rear_3q_view", "Rear three-quarter", REAR, (465, 620), 1166, .72, 420),
    ("back", "04_back_view", "Straight back", BACK, (450, 641), 1133, .77, 420),
    ("closeup", "03_closeup_bust", "Close-up bust", BUST, (512, 753), 1024, .85, 460),
]


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def png(path, image):
    path.parent.mkdir(parents=True, exist_ok=True)
    chunks = PngImagePlugin.PngInfo()
    chunks.add(b"sRGB", b"\x00")
    image.save(path, pnginfo=chunks)


def read_image(archive, name):
    with Image.open(BytesIO(archive.read(name))) as image:
        pixels = np.array(image.convert("RGBA"))
    pixels[pixels[:, :, 3] == 0, :3] = 0
    return Image.fromarray(pixels)


def parent_of(part, bust):
    if bust:
        if part.startswith(("eyes_", "mouth_")) or part == "hair_bangs":
            return "head_base"
        return {
            "shoulders_torso": "character_root", "neck": "shoulders_torso",
            "cloak_collar_back": "shoulders_torso", "head_base": "neck",
        }[part]
    stem, side = part[:-2], part[-1]
    if part.endswith(("_l", "_r")):
        if stem in ("forearm", "hand", "foot", "shin"):
            return {"forearm": "upper_arm", "hand": "forearm",
                    "foot": "shin", "shin": "thigh"}[stem] + "_" + side
        if stem in ("cloak_skirt", "thigh"):
            return "pelvis"
        if stem == "upper_arm":
            return "torso"
    return {
        "pelvis": "character_root", "torso": "pelvis", "neck": "torso", "head": "neck",
        "cloak_skirt": "pelvis", "collar_cloak_back": "torso",
        "hair_back": "head", "hair_bangs": "head", "ponytail": "head",
    }[part]


def create_pack(archive):
    catalog = []
    for rig, folder, view, pivots, center, ground, scale, ground_offset in RIGS:
        target = Path("rigs") / rig
        catalog.append(dict(rig_id=rig, path=target.as_posix(), view=view, facing="+x"))
        parts, trims, limits = [], [], {}
        preview = read_image(archive, folder + "/preview.png")
        png(PACK / target / "preview.png", preview)
        canvas = list(preview.size)
        files = sorted(n for n in archive.namelist() if n.startswith(folder + "/layers/"))
        found = {Path(n).stem[3:].lower() for n in files}
        if found != pivots.keys():
            raise ValueError(f"{rig} layer names disagree with pivot list")

        parents = {part: parent_of(part, rig == "closeup") for part in pivots}
        for order, filename in enumerate(files, 1):
            part = Path(filename).stem[3:].lower()
            art = read_image(archive, filename)
            assert list(art.size) == canvas, filename
            alpha = art.getchannel("A")
            x, y, right, bottom = bounds = alpha.getbbox()
            width, height = right - x, bottom - y
            pivot, angles = pivots[part][:2], pivots[part][2:]
            source = target / "masters" / (part + ".png")
            asset = target / "parts" / (part + ".png")
            png(PACK / source, art)
            png(PACK / asset, art.crop(bounds))

            group = part.split("_", 1)[0] if part.startswith(("eyes_", "mouth_")) else None
            z = {"eyes": 5, "mouth": 7}.get(group, order)
            child_distances = [math.dist(pivot, pivots[child][:2])
                               for child in pivots if parents[child] == part]
            length = 1.0 if group else max(1.0, max(child_distances, default=min(width, height) / 2))
            if angles:
                limits[part] = dict(min_deg=angles[0], max_deg=angles[1])
            parts.append(dict(
                name=part, parent=parents[part], pivot_px=list(pivot), length_px=length,
                z=z, swap_group=group, neutral=not group or part.endswith("_neutral"),
                articulated=bool(angles), persistent=False,
            ))
            trims.append(dict(
                part=part, source=source.as_posix(), asset=asset.as_posix(), canvas=canvas,
                trim=[x, y, width, height], pivot=list(pivot),
                opaque_pixels=int(np.count_nonzero(alpha)),
                offset_px=[x + width / 2 - pivot[0], y + height / 2 - pivot[1]],
                scale_units=[width * UPP, height * UPP],
            ))
        if rig == "closeup":
            # A limited head control is supplied in the authored pose. The bust
            # artwork is not submitted to the body-joint disk sweep.
            limits["head_base"] = dict(min_deg=-8, max_deg=8)
        write_json(PACK / target / "master_spec.json", dict(
            schema_version=2, rig_id=rig, canvas=canvas, root_origin_px=list(center),
            ground_y_px=ground, rotation_sign=1, reference_viewport=VIEWPORT,
            reference_clip_scale=scale, reference_ground_offset_px=ground_offset,
            reference_jump_lift_screen_px=0, parts=parts, joint_limits=limits, key_cels=[],
        ))
        write_json(PACK / target / "trim_table.json", dict(
            schema_version=1, rig_id=rig, canvas=canvas, viewport=VIEWPORT,
            view_height_world=VIEW_HEIGHT, units_per_pixel=UPP, parts=trims,
        ))
    write_json(PACK / "pack.json", dict(
        schema_version=2, character_id="itachi_supplied_layers", default_rig="front",
        rigs=catalog, mirror_policy="require_left_variant", alpha_mode="straight",
        reference={"turnaround": "rigs/front/preview.png",
                   "expression": "rigs/closeup/preview.png"},
    ))


if __name__ == "__main__":
    with ZipFile(sys.argv[1]) as archive:
        create_pack(archive)
