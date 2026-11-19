ALPHA ANIMATION ENGINE — WINDOWS PACKAGE
========================================

The package contains anim_headless.exe, anim_app.exe, ffmpeg.exe, ffprobe.exe,
LICENSE.txt, FFMPEG-LICENSE.txt and manifest.json. The manifest records SHA256
hashes and whether the source checkout was dirty when the package was staged.

Run the exporter with an existing project document:
  anim_headless.exe export --project <document.json> --output <out.mp4> --frames 0..600

The exporter currently resolves FFmpeg using config/default.toml. Configure it
for the target machine before running the exporter. Bundling the executables
does not automatically change that configuration.

FFmpeg is subject to the terms in FFMPEG-LICENSE.txt. Rust dependencies have
separate licenses. The current package does not collect their license texts.
