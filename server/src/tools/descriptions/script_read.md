Reads Luau source with line numbers that `script_edit` accepts. Source is the editor's live buffer, unsaved typing included.

Pass every script in one call. An entry is a bare path, or `{path, startLine, endLine}`; the top-level range is the default for entries without one. A script bound to a file on disk is flagged: edit the file instead, or its writer will overwrite your change silently.

`open` puts a script on the user's screen at a line; use it only to show them something.

`target="live"` reads the PUBLISHED place without Studio. It can only walk Folders and scripts (not through a Model or Part) and each path segment costs a round trip, so expect seconds. `list: true` shows what is under a path.
