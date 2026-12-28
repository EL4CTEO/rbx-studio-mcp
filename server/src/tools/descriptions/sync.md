Mirrors the place's scripts into a folder on disk, so you can edit code with your own file tools and send it back in one call. Studio stays where the game runs.

Layout is Rojo-style: `ServerScriptService/Main.server.luau` is a Script, `.client.luau` a LocalScript, `.luau` a ModuleScript; a script with children is a folder holding `init.server.luau` (or `init.client.luau`, `init.luau`). New files become new scripts; a moved or renamed file moves the script itself.

`status` is a dry run. `sync` goes both ways, `pull` only Studio -> disk, `push` only disk -> Studio. `watch` keeps both in step until `stop`; its conflicts and errors are appended to your next tool reply.

Nothing is overwritten blind: a file changed on both sides is a conflict, left alone, with Studio's version in `.rbx-sync/conflicts/`. Merge it and sync again, or pass `prefer`. Deleting a file deletes the script (one Ctrl+Z in Studio); a script deleted in Studio moves its file to `.rbx-sync/trash`. A first sync deletes nothing.

`export` writes a UI or other instance tree as a build file (`StarterGui/Shop.build.json`, the fields `create` takes); edit it, then `build` or any sync rebuilds the tree in one undo step, keeping its scripts. Build files are two-way too.

Scripts headed for Studio are checked with the bundled luau-lsp against Roblox's types. One with a syntax error is held back (under Failed); type errors and lints come with file:line:col. `watch` pushes first and reports after. `check` only checks.
