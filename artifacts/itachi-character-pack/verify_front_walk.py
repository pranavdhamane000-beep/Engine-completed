"""Check the walk contacts and confirm that the full preview has no extra actor."""

import json
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

import numpy as np

from author_front_walk import FRAMES, GALLERY_FRAMES, PROJECT, ROOT, WALK
from verify_review import decode, pixels


def silhouette(rgb):
    rows, columns = np.where(np.max(rgb, axis=2) < 140)
    return [int(columns.min()), int(rows.min()), int(columns.max()), int(rows.max())]


def check():
    walk = WALK / "itachi-front-walk.mp4"
    gallery = ROOT / "itachi-rig-review-v2.mp4"
    result = {"walk_frames": FRAMES, "gallery_walk_start": GALLERY_FRAMES, "samples": {}}
    for index in (0, 6, 12, 18, 42, 66, 90):
        left = pixels(decode(walk, index))[:, :, :3].astype(np.int16)
        right = pixels(decode(gallery, index + GALLERY_FRAMES))[:, :, :3].astype(np.int16)
        diff = np.abs(left - right)
        changed_fraction = float(np.mean(diff.max(axis=2) > 20))
        # GOP placement differs between the two encoded MP4s. Their decoded
        # pixels can differ slightly without an extra character in the shot.
        if changed_fraction > .01:
            raise ValueError(f"Gallery and standalone walk differ at frame {index}")
        result["samples"][str(index)] = {
            "mean_channel_difference": round(float(diff.mean()), 4),
            "fraction_pixels_with_channel_difference_gt_20": round(changed_fraction, 6),
            "silhouette_bounds": silhouette(left),
        }
    for frame in (59, 60, 66):
        (WALK / f"gallery-{frame}.png").write_bytes(decode(gallery, frame))
    (WALK / "verification.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2))


def bundle():
    files = [ROOT / name for name in (
        "README-v2.txt", "itachi-rig-review-v2.mp4", "pack-validation.json",
        "evidence/render-checks.json", "evidence/knee-measurements.json",
        "project/itachi-base.anim.json", "project/itachi-rig-review-v2.anim.json",
        "project/front-knee-diagnostic.anim.json",
        "front-walk/itachi-front-walk.anim.json", "front-walk/itachi-front-walk.mp4",
        "front-walk/source-walk-sheet.png", "front-walk/imagegen-prompt.txt",
        "front-walk/verification.json",
    )]
    for folder in (ROOT / "pack", PROJECT / "assets", WALK / "assets", WALK / "cels"):
        files.extend(sorted(path for path in folder.rglob("*") if path.is_file()))
    for folder, name in ((PROJECT, "itachi-rig-review-v2.anim.json"),
                         (WALK, "itachi-front-walk.anim.json")):
        doc = json.loads((folder / name).read_bytes())
        for record in doc["assets"]["records"].values():
            digest = record["content_hash"]
            path = folder / "assets" / "objects" / digest[:2] / digest[2:4] / digest
            if path.stat().st_size != record["byte_length"]:
                raise ValueError(f"Asset length mismatch for {path}")
    zipped = ROOT / "itachi-engine-pack-v2.zip"
    with ZipFile(zipped, "w", compression=ZIP_DEFLATED) as archive:
        for path in files:
            archive.write(path, path.relative_to(ROOT).as_posix())
    with ZipFile(zipped) as archive:
        if archive.testzip() is not None or len(archive.namelist()) != len(files):
            raise ValueError("Walk bundle integrity check failed")
    print(f"{zipped}: {len(files)} files, {zipped.stat().st_size} bytes")


if __name__ == "__main__":
    check()
    bundle()
