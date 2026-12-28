Searches Luau source across the place, unsaved edits included; returns matching lines with paths and line numbers. Far cheaper than reading whole scripts to find a definition or use.

Patterns are Lua patterns, not regular expressions: `%` escapes, no alternation, `-` is lazy. Set `literal` for plain text, usually right for identifiers. Pass several identifiers together as `patterns` (literal, up to 16).

`mode="files"` lists matching scripts only; `mode="counts"` counts matching lines per pattern. Results carry each script's `rev`, which `script_edit` takes as `revision`.
