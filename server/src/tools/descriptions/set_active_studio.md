Chooses which connected Studio other tools target by default. Use it after `list_studios`, and when the user switches place. It lasts until changed or that Studio disconnects, and affects only this MCP connection.

SUBAGENTS SHARE THEIR PARENT'S CONNECTION: calling this in one silently retargets the parent and every sibling, and later calls succeed against the wrong place. Inside a subagent, pass `studioId` on each call instead.
