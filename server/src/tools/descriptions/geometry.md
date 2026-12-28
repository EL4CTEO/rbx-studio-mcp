Reshapes solid geometry. Each call is one undo step.

`union` merges, `subtract` cuts the `with` parts out of `path`, `intersect` keeps the overlap. Parts must overlap: `intersect` errors otherwise, but `subtract` returns an UNCHANGED copy and reports success, so compare its size with the original. Material, colour, texture and anchoring are kept.
`fragment` shatters a part into random debris. `segment` cuts a MeshPart into parts you NAME, e.g. a body and four wheels; it takes tens of seconds.
`sweep` builds the volume a part passes through: `to` for a slide, `spin` degrees with a `pivot` for a hinge. `checkAgainst` reports what it overlaps ('does this door hit the wall'); `keep: false` cleans up after measuring.
`mesh` reads real triangle and vertex counts, and mesh size against part size. Only for meshes the Studio user or experience owner OWNS; others are listed as skipped.
`mirror` copies instances across a plane, by default the middle of the selection; `copy: false` flips the originals. Meshes are not remade, so an asymmetric one still reads the same way round.
