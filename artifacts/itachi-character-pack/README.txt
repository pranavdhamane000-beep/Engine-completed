Itachi character pack and animation review

Open project/itachi-rig-review.anim.json in the animation engine. Keep
project/assets beside the project file. pack/ contains the reusable authoring
pack, including the pivot, hierarchy, draw order and trim metadata.

itachi-rig-review.mp4 shows the four rigs, expression swaps and left knee
checks. The timeline runs at 24 fps.

Frame  0   Front view
Frame 12   Rear three-quarter view
Frame 24   Straight-back view
Frame 36   Close-up, neutral
Frame 42   Eyes closed and mouth clenched
Frame 48   Eyes open and mouth open
Frame 54   Close-up, neutral again
Frame 60   Front view
Frame 66   Front left knee at 90 degrees
Frame 72   Front left knee at 135 degrees
Frame 78   Front left knee at rest

The pack validator and importer accepted all four rigs and all 67 layers.
Each rig's first reviewed frame exactly matched an independent standalone
render. The neutral expression returned to the same rendered pixels.
The front left knee's maximum measured width deviations were 0.408% at
90 degrees and 1.639% at 135 degrees. The coverage disk was fully filled in
all three poses. These checks used the supplied artwork and rigid bindings.

The review project keeps unverified joints fixed, including the rear hips
and the elbows. The supplied rear thighs start below the cloak and lack
underpaint around the hips for wide movement. The knee measurements cover
one joint. Visual approval and full production release verification remain
open.
