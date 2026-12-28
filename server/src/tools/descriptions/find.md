Searches the data model by name, class, property value and/or tag. All filters must match, so "anchored BaseParts under Workspace.Map whose name contains door" is one call. Prefer it over `tree` when you know what you want; narrow with `path` on TOO_BROAD.

`op="tags"` lists the tags the place uses, with counts and example paths. Call it before filtering by tag in an unfamiliar place: a misspelt tag and an unused one both return nothing.

`selector` is the engine's query language and the fastest option. Use it when tree shape matters (`Model > Part`) or one call should answer two questions (`Part, Model`); the other filters still apply.
