Acts on the PUBLISHED experience and its players, not on the place open in Studio.

`restart` rolls live servers onto the published version, over 10 minutes by default. Without it, players keep the old code until their server empties.
`message` publishes to MessagingService. Only servers subscribed to that exact topic get it; success does not mean anything was listening.
`ban` / `unban` restrict joining; `bans` lists them. Without `durationSeconds` a ban is PERMANENT. `displayReason` is shown to the player, `privateReason` is not. `placeId` limits it to one place.
`user` turns a name into an id. `inventory` lists passes, badges and assets owned.
`servers` lists live servers; `logs` reads one's errors and warnings by `jobId`, with stack traces, about three minutes behind.
`products` lists developer products and passes with ids and prices. `sell` creates one, or changes one given `itemId`.
`analytics` reads a metric over a date range, optionally split by `breakdown` (Platform, Country...). Common: DailyActiveUsers, Visits, DailyRevenue, PayingUsers, ForwardD1Retention, AverageSessionLengthMinutes, PeakConcurrentPlayers, ClientCrashCount, ClientFpsP50. Give `days` (whole UTC days) or `startTime` and `endTime`.
`events` lists scheduled events or reads one by `eventId`; `schedule` creates or changes one; `cancel` deletes it. Players see them on the experience's page.

Needs an Open Cloud key and universe id, which the user sets with `cloud` in the Studio panel.
