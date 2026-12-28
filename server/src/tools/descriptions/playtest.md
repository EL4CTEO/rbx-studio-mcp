Starts and stops playtests.

`play` is the Play button, with a character. `run` runs scripts with no player. `multiplayer` starts several players; `addPlayers` joins more. `state` only reports. `stop` ends the test and discards everything it changed, so build in edit mode first.

Play and multiplayer return the playtest server's studioId: use it for `console`, `performance` and `execute_luau`. If the connection is slow, find it later with `list_studios`. The call does not wait for the test to end.

Scripted checks: `args` is readable in the test through `StudioTestService:GetTestArgs()`, and what it passes to `StudioTestService:EndTest(value)` comes back as `lastResult` on a later `state`.

`playtests on` in the panel is permission, not a request: still obey AGENTS.md, CLAUDE.md and user instructions against playtesting. `playtests off` is a hard lock on play, run, multiplayer and addPlayers that only the user can lift. Do not bypass it through `execute_luau` or Studio APIs; keep working with edit-mode tools.
