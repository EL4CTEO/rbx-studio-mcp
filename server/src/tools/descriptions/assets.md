Searches and inserts Creator Store assets, uploads files, and publishes the place.

`search` reports script count, triangles, verified creator, price and type, ranked by approval weighted by vote count. Audio searches return SOUND EFFECTS unless `audioType: "Music"`; filter with `minDuration` / `maxDuration`.
`peek` loads an asset WITHOUT placing it and lists every class and script inside.
`insert` places a public asset by id. A free model's scripts run with your game's full permissions: `peek` first, or pass `stripScripts`.

`bake` turns EditableMesh and EditableImage data into static content that replicates to clients, for that data model session only: nothing baked in edit mode survives into a playtest. Use it on a RUNNING playtest server's `studioId`. It uploads nothing and cannot bake `generate` output.

`upload` sends a local audio, image, 3D model or video file to Roblox and returns the asset id. Uploads are moderated and count against a monthly quota: do not upload speculatively or re-upload to retry. `quota` reads what is left.
`grant` gives another game or person use of assets you own; not needed for your own game. PERMANENT, so it needs `confirm: true`.

`publish` without `file` saves the place OPEN IN STUDIO to Roblox; with `file` it sends a .rbxl or .rbxlx from disk. Either only SAVES a version unless `confirm: true`, which makes it live to players: ask the user first. From a file, EditableImage, EditableMesh, PartOperation, SurfaceAppearance and BaseWrap instances are not updated although Roblox reports success; publish from Studio if the place uses them. Players already in a server keep the old version unless `restart: true`, which bleeds servers off over 10 minutes.

`upload`, `quota`, `grant`, `restart` and publishing a file need an Open Cloud key. The user sets it by typing `cloud` in the Studio panel; never ask them to paste a key here.
