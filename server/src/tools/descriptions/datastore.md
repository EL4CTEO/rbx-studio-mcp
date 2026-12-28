Reads and writes the game's saved data. Use it for lost progress, reset stats, or items that come back after a rejoin.

`kind`: "data" (default) is DataStoreService, permanent and versioned; "memory" is MemoryStoreService (target="live" with a hash map name in `store`: `list` pages keys and values, `get` reads one key); "ordered" (live only) is the leaderboard backend, listed highest first.

For a bug report: `list` without a store, `list` with one, `get` the player's key, then `versions` and `get` with a `version` to see what it held BEFORE it broke.

`target="live"` goes to Roblox directly and sees what running servers see; use it for questions about real players. It needs an Open Cloud key and universe id, set by the user with `cloud` in the Studio panel. The default goes through Studio and needs a published place with 'Enable Studio Access to API Services' on (MemoryStore does not).

Writes on `kind="data"` need `confirm: true`: there is NO undo. Read the key first.

`op="snapshot"` asks Roblox to snapshot every data store. TAKE ONE BEFORE ANY LIVE WRITE. One per UTC day: the result says whether this call took it, and later writes are not covered.
