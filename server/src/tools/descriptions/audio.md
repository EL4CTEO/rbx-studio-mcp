Builds and inspects the modern audio graph: AudioPlayer, emitters, effects and the Wires between them. Nothing is connected until a `Wire` joins two named pins, and a missing wire is silence with no error.

`graph` builds a whole working chain in one undoable step: `kind="world"` for a sound from a part, `kind="ui"` for menus and music. `effects` splices in reverb, EQ or a fader.
`speech` makes voice lines from text as real audio assets; feed the returned asset to `graph`.
`wire` joins two existing instances.
`inspect` reports every connection, including those with Connected = false, the usual reason for silence.

For a plain one-off noise a `Sound` made with `create` is shorter.
