Creates Script, LocalScript or ModuleScript instances with their source. Batch related scripts: one call is one undo step, and the reply says whether the recording actually opened. Change existing scripts with `script_edit`.

Prefer `Script` with `runContext: "Client"` over `LocalScript`, EXCEPT inside StarterGui, StarterPack, StarterPlayerScripts and StarterCharacterScripts. Those are copied into each player, so a non-Legacy Script there runs more than once and a Legacy one never runs: use `LocalScript`.
