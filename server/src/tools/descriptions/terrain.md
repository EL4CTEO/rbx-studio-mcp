Fills, repaints and clears Roblox terrain. Terrain is not instances, so `create`, `find` and `modify` do not reach it.

`fill` applies an ARRAY of solids as one undo step: `block` and `wedge` need `size`, `ball` needs `radius`, `cylinder` needs `radius` and `height`. A hill is several overlapping balls. To CARVE, fill with material `Air`.
`replace` swaps one material for another in a region, keeping the shape.
`clear` empties a region, or everything with confirm=true.
`stats` says whether the place uses terrain, not where: take a `screenshot`.
`materials` manages the 64 custom slots (base material, optional MaterialVariant, tint) with `action` list | set | reset. Slot writes are NOT undoable; the reply gives the `previous` value. Plugins cannot fill by custom slot.

Positions are the solid's centre in studs, "x, y, z". The voxel grid is 4 studs; nothing thinner survives.
