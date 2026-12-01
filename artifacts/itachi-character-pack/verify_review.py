"""Render independent references and extract stills from the engine export."""

import json
import subprocess
from io import BytesIO
from pathlib import Path

import numpy as np
from PIL import Image

from author_review import PROJECT, ROOT, SWITCH_FRAMES, track, write

ENGINE = Path("D:/spare/anim_engine_target/debug/anim_headless.exe")
FFMPEG = Path("D:/ffmp/ffmpeg-9.0.2-essentials_build/bin/ffmpeg.exe")
REVIEW = ROOT / "itachi-rig-review.mov"
EVIDENCE = ROOT / "evidence"
REPO = ROOT.parents[1]


def render(project, output, frames):
    result = subprocess.run([
        str(ENGINE), "export", "--project", str(project), "--output", str(output),
        "--frames", frames, "--width", "864", "--height", "1024",
        "--codec", "prores-mov", "--quality", "high", "--alpha", "keep",
        "--timeout", "180", "--overwrite",
    ], cwd=REPO, capture_output=True, text=True)
    if result.returncode:
        raise RuntimeError(result.stderr)
    return json.loads(next(line for line in reversed(result.stdout.splitlines()) if line.startswith("{")))


def decode(movie, frame):
    result = subprocess.run([
        str(FFMPEG), "-v", "error", "-i", str(movie),
        "-vf", f"select=eq(n\\,{frame})", "-frames:v", "1", "-c:v", "png",
        "-pix_fmt", "rgba", "-f", "image2pipe", "pipe:1",
    ], check=True, capture_output=True)
    return result.stdout


def pixels(png):
    with Image.open(BytesIO(png)) as image:
        return np.array(image.convert("RGBA"))


def delta(a, b):
    diffs = np.abs(a.astype(np.int16) - b.astype(np.int16))
    return {
        "pixels_different": int(np.count_nonzero(np.any(diffs, axis=2))),
        "max_channel_difference": int(diffs.max()),
    }


def review():
    EVIDENCE.mkdir(exist_ok=True)
    results = {"switches": {}, "expressions": {}}
    for rig, frame in SWITCH_FRAMES.items():
        switched = decode(REVIEW, frame)
        (EVIDENCE / f"{rig}.png").write_bytes(switched)
        standalone = EVIDENCE / f"reference-{rig}.mov"
        render(PROJECT / f"reference-{rig}.anim.json", standalone, f"{frame}..{frame + 1}")
        results["switches"][rig] = {"frame": frame, **delta(pixels(switched), pixels(decode(standalone, 0)))}

    neutral = pixels(decode(REVIEW, 36))
    for label, frame in [("blink-clench", 42), ("mouth-open", 48),
                         ("neutral-return", 54), ("front-knee-90", 66),
                         ("front-knee-135", 72)]:
        still = decode(REVIEW, frame)
        (EVIDENCE / f"{label}.png").write_bytes(still)
        if frame < 60:
            results["expressions"][label] = {"frame": frame, **delta(neutral, pixels(still))}

    # Render the front knee with its thigh and shin isolated so the long
    # cloak does not obscure the measured silhouette.
    diagnostic = json.loads((PROJECT / "reference-front.anim.json").read_bytes())
    scene = next(iter(diagnostic["scenes"].values()))
    binding = next(iter(scene["characters"].values()))
    for art in binding["bindings"]:
        node = scene["nodes"][art]
        node["properties"]["visible"] = track("Bool", node["name"] in ("thigh_l", "shin_l"))
    target = PROJECT / "front-knee-diagnostic.anim.json"
    write(target, diagnostic)
    movie = EVIDENCE / "front-knee-diagnostic.mov"
    render(target, movie, "65..73")
    for label, frame in [("knee-neutral", 0), ("knee-90", 1), ("knee-135", 7)]:
        (EVIDENCE / f"{label}.png").write_bytes(decode(movie, frame))
    (EVIDENCE / "render-checks.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(results, indent=2))


if __name__ == "__main__":
    review()
