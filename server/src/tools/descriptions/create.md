Creates instances with properties, attributes and tags, as one undoable step. Nest with `children` to build a whole model in one call instead of guessing the path of a parent you just made.

Property names are checked first, so a typo comes back with the closest real names. Use `script_create` for scripts. `json` takes Studio's "Copy as JSON" format, as `inspect format="studio-json"` produces.
