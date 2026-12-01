"""Measure the exported knee silhouette at neutral, 90 and 135 degrees."""

import copy
import json
from pathlib import Path

import numpy as np
from scipy.ndimage import map_coordinates

from author_review import PROJECT, ROOT, track, write
from build_pack import FRONT, RIGS, VIEWPORT
from verify_review import EVIDENCE, decode, pixels, render


def measure():
    diagnostic = json.loads((PROJECT / "front-knee-diagnostic.anim.json").read_bytes())
    isolated = copy.deepcopy(diagnostic)
    scene = next(iter(isolated["scenes"].values()))
    for art in next(iter(scene["characters"].values()))["bindings"]:
        node = scene["nodes"][art]
        node["properties"]["visible"] = track("Bool", node["name"] == "shin_l")
    target = PROJECT / "front-shin-measurement.anim.json"
    write(target, isolated)
    movie = EVIDENCE / "front-shin-measurement.mov"
    render(target, movie, "65..73")

    _, _, _, _, root, ground, scale, ground_offset = RIGS[0]
    pivot = np.array(FRONT["shin_l"][:2], dtype=float)
    origin = np.array([864 / 2 + (pivot[0] - root[0]) * scale,
                       VIEWPORT[1] / 2 + ground_offset + (pivot[1] - ground) * scale])
    down = np.array(FRONT["foot_l"][:2]) - pivot
    down /= np.linalg.norm(down)
    lateral = np.arange(-70, 70.01, .25)
    offsets = (20, 30, 40)
    yy, xx = np.mgrid[:1024, :864]
    trim = json.loads((ROOT / "pack/rigs/front/trim_table.json").read_bytes())
    sizes = [min(row["trim"][2:]) for row in trim["parts"]
             if row["part"] in ("shin_l", "thigh_l")]
    disk = (xx + .5 - origin[0]) ** 2 + (yy + .5 - origin[1]) ** 2 <= (min(sizes) * .4 * scale) ** 2
    result = {"method": "three cross-sections perpendicular to the rotated shin, "
                        "using isolated rendered alpha at 50% coverage",
              "distances_below_pivot_screen_px": offsets, "angles": {}}
    for angle, frame in [(0, 0), (90, 1), (135, 7)]:
        shin = pixels(decode(movie, frame))[:, :, 3]
        pair = pixels(decode(EVIDENCE / "front-knee-diagnostic.mov", frame))[:, :, 3]
        theta = np.deg2rad(angle)
        c, s = np.cos(theta), np.sin(theta)
        forward = np.array([[c, -s], [s, c]]) @ down
        normal = np.array([forward[1], -forward[0]])
        widths = []
        for offset in offsets:
            locations = origin + offset * forward + lateral[:, None] * normal
            section = map_coordinates(shin, (locations[:, 1] - .5, locations[:, 0] - .5), order=1)
            inside = section >= 128
            center = int(np.argmin(np.abs(lateral)))
            if not inside[center]:
                raise ValueError(f"center of shin is transparent at {angle} degrees")
            start, end = center, center
            while start > 0 and inside[start - 1]:
                start -= 1
            while end + 1 < len(inside) and inside[end + 1]:
                end += 1
            widths.append((end - start + 1) * .25)
        result["angles"][str(angle)] = {
            "widths_screen_px": widths,
            "pivot_disk_samples": int(disk.sum()),
            "uncovered_samples": int(np.count_nonzero(pair[disk] < 128)),
        }
    base = np.array(result["angles"]["0"]["widths_screen_px"])
    for entry in result["angles"].values():
        deviation = np.abs(np.array(entry["widths_screen_px"]) / base - 1.0)
        entry["max_width_deviation_percent"] = round(float(deviation.max()) * 100, 3)
        entry["width_within_10_percent"] = bool((deviation <= .1).all())
    write(EVIDENCE / "knee-measurements.json", result)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    measure()
