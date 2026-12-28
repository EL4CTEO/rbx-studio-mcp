Controls which parts collide, and answers what is physically there.

Groups: `create` a group, `assign` parts or models to it, then set what it is `collidable` with. This is the way to let things pass through each other; turning CanCollide off drops them through the floor too. Groups are not undoable and stay in the place, so `remove` ones made to try something. "Default" cannot be removed. A `WorldModel` in a ViewportFrame has its own groups: pass `worldModel`.

Queries: `cast` fires a ray, block, sphere or a part's own shape and reports the first hit: part, point, normal, material, distance. `overlap` lists what is inside a box, a radius or an existing part. Use them for what paths and properties cannot show: a door frame clipping a wall, a spawn buried in the floor, a clear line of sight. Pass `collisionGroup` in places that use groups, or a cast can report a clear path the player cannot walk. A miss is `hit: false`.
