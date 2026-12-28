Snapshot of the connected Studio: place name and id, mode (edit / run / play), selection, open scripts, data model size.

Call it FIRST in a session, before and after `playtest`, and whenever a tool reports NO_STUDIO or TIMEOUT: it is the cheapest way to tell a disconnected plugin from a failing request.

`openScripts` is what the user is working on: path, cursor line, selected text and visible lines per open tab. Use it for 'this function' or 'the script I'm in' instead of searching or asking. Studio exposes no focused tab; with several open, prefer the one holding a selection, otherwise ask.

Selection is capped at 50 entries, selected text at 400 characters.
