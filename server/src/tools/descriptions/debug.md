Tracepoints that record the stack and variables when hit, plus remote and collision capture.

Breakpoints never pause for you: one fires, captures the call stack and locals, and execution goes on. Read them with `op="snapshots"`. Set them in the EDITOR session before starting a playtest.
- `condition`: Luau expression, e.g. `health < 0`.
- `logMessage`: also a Luau EXPRESSION, not a template: `"health=" .. tostring(health)`. It prints one line (read it with `console`) instead of capturing the frame. One that throws shows as "Breakpoint ... ignored" in `console`, while `set` still says Verified.
- Each fires ONCE PER RUN, not once per loop pass, and a log expression reads the loop control variable as nil. To watch a loop, print from the code.
- One breakpoint per line. Put it on a line that does something: on a `return`, `end` or bare declaration it can verify and never fire.

`remotes` observes RemoteEvent traffic for one player, both ways: counts, calls/sec and two argument-shape samples per remote. No RemoteFunctions. Needs the playtest server studioId. 5 seconds by default, max 15.

`collisions` watches a part or model and returns a row per colliding pair, hardest first: contact point, normal, velocities, impact speed. Needs a running playtest; `target="client"` reads the client's simulation. Set `minSpeed` to drop resting contact.
