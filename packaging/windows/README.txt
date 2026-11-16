ALPHA ANIMATION ENGINE — PACKAGED BUILD
=======================================

This directory is the Windows distribution layout produced by
packaging/windows/layout.ps1. It is assembled at packaging time; the
executables are NOT committed to the repository.

CONTENTS AFTER A STAGING RUN
----------------------------
  anim_headless.exe   Headless exporter and determinism runner.
                      Subcommands: export, determinism.
  anim_app.exe        Editor application.
  ffmpeg.exe          Bundled FFmpeg, pinned by version in the manifest.
  ffprobe.exe         Bundled FFprobe.
  README.txt          This file.
  LICENSE.txt         Distribution terms.

Nothing else is required. A missing entry above is a packaging failure, and
tools/verify_release.ps1 reports it as one (use -AllowUnstagedBinaries only on
a pre-staging tree, which the gate then records as a waived check rather than
passing it).

RUNNING THE EXPORTER
--------------------
  anim_headless.exe export --project <document.json> --output <out.mp4> ^
                           --frames 0..600

The document is a project JSON file written by the editor. The exporter
resolves FFmpeg from config/default.toml, not from PATH.

TOOLCHAIN AND REPRODUCIBILITY
-----------------------------
Builds are pinned by rust-toolchain.toml, and Cargo.lock is committed and
frozen. A byte-reproducible build therefore requires that same toolchain
version; the release gate refuses an uncommitted Cargo.lock.

This package is produced from an unmodified checkout of the repository. The
release gate (tools/verify_release.ps1) is what establishes which claims about
this package are verified; its final banner lists any check that was waived or
not run, so a green banner here should be read together with that output.
