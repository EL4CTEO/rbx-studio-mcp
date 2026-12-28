local Assets = ...
local function code(params)
	local ok, err = pcall(Assets.publish, params)
	assert(not ok, "expected a refusal")
	return err.code
end

-- Saving is the default, and the flag is always spelled out: the engine publishes without it.
local saved = Assets.publish({ placeId = 42 })
assert(saved.published == false and calls[1].SaveWithoutPublish == true)
assert(Assets.publish({ placeId = 42, live = "yes" }).published == false, "only `true` publishes")
local live = Assets.publish({ placeId = 42, live = true })
assert(live.published == true and calls[3].SaveWithoutPublish == false and live.universeId == 7)

-- Nothing is saved from a playtest, over another place, or after the call was cancelled.
assert(code({ placeId = 43, live = true }) == "WRONG_PLACE")
game.PlaceId = 0
assert(code({ placeId = 0, live = true }) == "WRONG_PLACE")
game.PlaceId = 42
studio.context = "server"
assert(code({ placeId = 42, live = true }) == "NOT_EDITING")
studio.context = "edit"
studio.expired = true
assert(code({ placeId = 42, live = true }) == "CANCELLED")
studio.expired = false
assert(#calls == 3)

studio.failure = "no permission"
assert(code({ placeId = 42, live = true }) == "PUBLISH_FAILED")
print("publish: ok")
