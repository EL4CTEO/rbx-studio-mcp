-- Studio as far as publishing needs it: which place is open, and what was saved.
local calls = {}
local studio = { context = "edit", failure = nil, expired = false }
local AssetServiceStub = {}
function AssetServiceStub:SavePlaceAsync(options)
	if studio.failure then
		error(studio.failure, 0)
	end
	table.insert(calls, options)
end
local game = {
	PlaceId = 42,
	GameId = 7,
	GetService = function(_, name)
		return if name == "AssetService" then AssetServiceStub else {}
	end,
}
local Context = { of = function() return studio.context end }
function Dispatch.checkDeadline()
	if studio.expired then
		Dispatch.fail("CANCELLED", "too late")
	end
end
