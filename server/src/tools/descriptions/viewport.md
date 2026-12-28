Works with the 3D view and the Studio selection.

`select` sets, extends or shrinks the selection. Select what you just built, to show the user.
`focus` aims the camera at an instance and frames all of it; do this before `screenshot`. `from` changes the angle, `padding` the tightness.
`camera` sets or reads the camera directly, e.g. standing inside a room.
`raycast` reports the first thing a ray hits, with position, normal, distance and material: find the ground, or check a gap is clear.
`ui` audits an interface for faults properties do not show: off-screen, overlapping or zero-size elements, text too small or overflowing. It measures against the current `device`, so run it as-is and again on a phone. No playtest needed.
`textbounds` measures rendered text: pass `path` to learn whether a label's text fits, or `text` and `size`.
`uisnap` records every UI element under `path` (default StarterGui, or PlayerGui with target="client") and returns an id. Take one before restyling, then call again with `compareTo` to list everything added, removed and changed.
