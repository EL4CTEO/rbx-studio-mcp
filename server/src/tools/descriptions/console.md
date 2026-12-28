Reads Studio or playtest client output, warnings and runtime errors included, newest last. Use it after a playtest or `execute_luau`; errors usually name the script and line.

Filter with `level` or `pattern` rather than raising `limit` (2000 lines are held). Pass `nextCursor` as `since` to read only newer lines; a cursor belongs to one session and player. `mode="drain"` reads a busy log oldest first without gaps; keep the same filters. `group` collapses identical lines. A line marked `update` is an error whose stack trace arrived late.

Each session has its own log, from when its plugin loaded: for a playtest, pass the playtest's studioId, not the editor's. `target="client"` with that id reads the client; name the player in multiplayer.

Silence is not an all-clear: messages Studio itself raises may be missing or land in the other session. If a script misbehaves with nothing logged, ask the user what the Output window says.
