Emulates a real device in the Studio viewport, to find UI that breaks on phones: under the notch, off a short screen, too small to read.

`set` a device, then `screenshot`; add `playtest` for a running HUD. `list` gives ids with name, form factor and resolution, e.g. "iphone_16", "ipad_a16", "xbox".

`network` adds latency, jitter and packet loss, by `preset` (`wifi`, `4g`, `3g`, `poor`, `clear`) or by numbers. Then `playtest` and watch.

`stop` restores the normal viewport AND clears the network shaping. Always do it when finished: nothing on screen shows either is still on.
