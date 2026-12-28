Edits Luau source through the Studio script editor. Use it for any change to existing code.

A call is all-or-nothing, across scripts too: if one edit cannot be applied, nothing is written. Each edit picks one mode:
  find/replace — literal text, preferred. Fails if not unique, unless `replaceAll`; include enough surrounding lines.
  startLine/endLine + replacement — line numbers as you read them; several edits to one script do not shift each other.
  source — replaces the whole script. Only for small files or rewrites.

Pass `revision` (the `rev` from `script_read`) on every edit: if the script changed since, the batch is refused with STALE_SCRIPT. Line-range and `source` edits REQUIRE it (NEEDS_REVISION).

Undo is the script editor's own, per script: Ctrl+Z reverts that script, not the batch.

`target="live"` edits the PUBLISHED place: ONE edit, whole `source` only, NO undo, needs `confirm: true`. Read it first with `script_read target="live"` and send its `rev` as `revision`. Running servers keep the old code until `universe op="restart"`.
