Lists connected Studio windows: studioId, place name, context, transport, connection time, and which is active.

Call it when a tool reports AMBIGUOUS_STUDIO or the user mentions another place or window. With one Studio open, tools target it automatically. With several, nothing is targeted until `set_active_studio`, or pass `studioId` on a single call.

Check `context`: a running playtest adds a second entry with the same place name and id. Anything created or changed in a 'playtest' context is thrown away when it stops, so target 'edit' unless the user wants the running game.
