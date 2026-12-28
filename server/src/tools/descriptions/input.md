Sends real keyboard and mouse input to a running playtest. Use it for anything bound to a control ('does E open the door'); use `character` for going places.

REQUIRES A RUNNING PLAYTEST: pass its studioId, not the editor's.

Steps run in order, so a sequence is one call. `hold` is how long a key or button stays down, `after` the wait before the next step. A `text` step types into the FOCUSED TextBox: click the box one step earlier. Keys Roblox reserves (Escape, Tab, F9...) come back as a warning; the other steps still run.

Mouse coordinates are viewport pixels from the top-left, exactly as read off a `screenshot`. Take it immediately before clicking: if the window was resized since, the click misses while reporting success. `landed` is the same click in the game's coordinates, a topbar lower, not an error; under an emulated device the shift is real, so re-read it after each click.

Success means the client confirmed delivery. On an error, check with `character op="state"`.
