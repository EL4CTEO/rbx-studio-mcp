Runs Luau in Studio's plugin context and returns what it printed, returned or threw. Tables come back as structures.

This is the escape hatch: `create`, `modify`, `delete`, `move`, `script_edit` and `find` validate input and are undoable; code here is neither. Good for reading what no tool exposes, one-off calculations, or an engine API nothing covers.

With target="studio":
- No timeout: an infinite loop hangs Studio until it is force-quit.
- `require` returns a second, freshly initialised copy of a module, so live state reads as empty. Read state from the DataModel, or print it from the game and use `console`.
- On a playtest server the code runs at script identity, without plugin-only APIs; the result says so.

`target="client"` runs in a player's playtest client VM, live `require` cache included. Needs the playtest server's studioId. Capped at 200 lines, 10 returns, depth 4, 50 entries. Connections made by the code do not outlive the call.

`target="live"` runs on Roblox's servers against the PUBLISHED place: real data, real players, NO undo. Read before you write; needs `confirm: true`. It is queued, so expect seconds; the reply has `state` and `logs`.
