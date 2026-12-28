Moves and acts as the player character in a running playtest.

`moveTo` pathfinds to a position or instance and reports whether it ACTUALLY ARRIVED and how far short it stopped.
`act`: jump, sit, stand, respawn, kill, teleport, and `equip`/`activate` for a Tool (Activate is what a click triggers). Teleport skips triggers and collisions on the way; walk to test those.
`state`: position, health, walk speed, humanoid state. Call it before and after.

For anything bound to a key or button use `input`.

REQUIRES A RUNNING PLAYTEST started with `playtest op="play"` (Run mode has no character): pass its studioId, not the editor's.
