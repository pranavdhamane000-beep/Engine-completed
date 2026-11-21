# ADR-0035 — Authored cameras in headless export

**Date** 2026-11-21

WP23 E3 connects saved camera tracks to the headless export pipeline, render history, and
the face solver. It uses the camera node role and named Cut markers from ADR-0008.

## Saved data and projection

A scene's optional `authored_cameras` map associates camera node IDs with projection,
clipping distances, orthographic height, shot classification, and pose/FOV keys. Keys use
project frame positions and hold outside the authored interval. `set_camera` replaces or
removes a track through the command processor. Document validation also checks the camera
node reference, lens values, and key order. Empty maps are omitted from the saved document.

The headless driver composes `anim_camera` with export to avoid a dependency cycle through
scene and simulation. The driver samples a track using the output's rational aspect ratio.
The authored pose looks along local +Z. The driver converts that convention to the -Z lens
matrix and passes the resulting WGPU view-projection to render extraction. The renderer
uses the same existing GPU camera block. Camera-local depth supplies the authored path's
draw sort. Scenes without an active authored camera use the existing 2D projection.

## History and face framing

The renderer uses the last successfully submitted camera matrix during motion. An authored
timeline cut resets the camera matrix pair on the first rendered frame after the marker,
including a cut naming the same camera. Resize and seek use the renderer's existing
invalidation rules. The current and previous object transforms still supply object motion.

Export shares its camera sample between rendering and face framing. `face.target_node`
identifies the pre-deformation artwork quad. Its evaluated scene transform or simulation
body translation determines the bounds. Homogeneous clipping precedes perspective division.
Screen height is the fraction of the image covered vertically. Camera side comes from the
direction to the camera along the face's local X axis. Orthographic shots use the reversed
view direction. Screen height drives the existing LOD thresholds and hysteresis.

A range export samples skipped frames at the same frame positions and simulation ticks as a
full export. Strict checks apply to rendered frames. Authored camera shots publish a cel
only at L0 and only for the solver's matching key and a covering record. Legacy shots use
the existing cel path. This closes the authored-camera portion of #29-R1.

This slice covers scripted/JSON camera authoring and headless export. Editor camera preview,
subject-driven camera movement, shot transitions, and combat integration are follow-ups.
