Reads engine counters and runs the profilers.

`snapshot`: frame, physics and render times, instance and part counts, draw calls, network, memory by category. Frame and network figures only mean something while the game runs.
`profile`: CPU per script over `seconds` (blocks that long). Start a playtest first.
`microprofile`: the last `frames` frames, engine scopes on every CPU thread ranked by self time, frame time p50/p95/max and what filled the worst frame. For spikes `profile` cannot explain. It includes Studio's own UI work. `export` saves an .x.html capture.
`coverage`: which lines ran. Pass `enable`, play, then read it FROM THE PLAYTEST session. It covers modules required after the start; scripts that start with the place report as unmeasurable, not dead. An empty `enable` stops it.
`scene`: instances by category, triangles and draw calls, assets holding memory with who uses them, and unparented instances (likely leaks). Triangles and draw calls cover only WHAT THE CAMERA SEES: frame with `viewport op="focus"` and compare like with like.
`audit`: references that point at nothing (deleted or private sounds, decals, animations), blank ids, Disabled scripts, same-named siblings. It loads assets to test them, so load errors in Output are expected.
