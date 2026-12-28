Makes 3D geometry from a text prompt with Roblox's Cube model. Tens of seconds per call; metered and moderated, so read the hint before retrying a failure.

THE SCHEMA decides how the result is split, and cannot be changed afterwards:
- `Body1` — one MeshPart, for props.
- `Car5` — `body`, `front left wheel`, `front right wheel`, `rear left wheel`, `rear right wheel`. For anything that drives.
- `groups` — your own list of part names.
A car made with `Body1` cannot be articulated; `geometry op="segment"` can still cut it into named parts.

`imageAssetId` conditions on a picture, with or without a prompt. `size` suggests proportions; low `maxTriangles` gives a low-poly look. Results arrive anchored.

EDIT MODE ONLY: a generated mesh reads as empty in a playtest and after a reopen until published as a real asset, and `assets op="bake"` does not fix that.
