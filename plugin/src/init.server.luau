--!strict
--[[
	rbx-studio -- plugin entry point.

	Owns the toolbar UI, this window's Studio identity, and the command loop.
	Handlers do the actual work; this file only wires them to the transport and
	reports what is happening to the console widget.
]]

local HttpService = game:GetService("HttpService")
local RunService = game:GetService("RunService")
local Selection = game:GetService("Selection")

local Commands = require(script.Commands)
local Config = require(script.Config)
local Console = require(script.Console)
local Backdrop = require(script.Backdrop)
local Palette = require(script.Palette)
Backdrop.setEnabled(plugin:GetSetting("background") ~= false)
-- The saved theme, before anything is drawn. An unknown id keeps the default.
local savedTheme = plugin:GetSetting("theme")
if typeof(savedTheme) == "string" then
	Palette.use(savedTheme)
end
local Dispatch = require(script.Dispatch)
local History = require(script.History)
local LogBuffer = require(script.LogBuffer)
local ClientRelay = require(script.ClientRelay)
local Mirror = require(script.Mirror)
local Phrase = require(script.Phrase)
local ScriptEdit = require(script.ScriptEdit)
local Transport = require(script.Transport)
local Debug = require(script.handlers.Debug)
local Assets = require(script.handlers.Assets)
local Capture = require(script.handlers.Capture)
local Character = require(script.handlers.Character)
local Geometry = require(script.handlers.Geometry)
local Generate = require(script.handlers.Generate)
local Terrain = require(script.handlers.Terrain)
local World = require(script.handlers.World)
local Spatial = require(script.handlers.Spatial)
local Audio = require(script.handlers.Audio)
local Discover = require(script.handlers.Discover)
local Exec = require(script.handlers.Exec)
local Instances = require(script.handlers.Instances)
local Perf = require(script.handlers.Perf)
local Playtest = require(script.handlers.Playtest)
local Viewport = require(script.handlers.Viewport)
local Input = require(script.handlers.Input)
local Device = require(script.handlers.Device)
local Data = require(script.handlers.Data)
local Api = require(script.handlers.Api)
local Scripts = require(script.handlers.Scripts)
local Sync = require(script.handlers.Sync)
local Analysis = require(script.handlers.Analysis)
local Session = require(script.handlers.Session)

local SETTING_PORT = "port"
local SETTING_AUTOCONNECT = "autoConnect"
local SETTING_FORCE_POLL = "forcePoll"
local SETTING_WIDGET_OPEN = "widgetOpen"
--[[
	Whether the panel is allowed to come up on its own at all.

	Separate from `widgetOpen`, which is where the user last left it. That one
	answers "was it open?"; this one answers "may it open itself?", and they are
	different questions -- someone who wants the panel there when they ask for it
	and nowhere else has no way to say so with a single remembered flag, because
	opening it once would arm it for every load afterwards.

	Off means the toolbar button is the only thing that opens it: not a place
	being opened, not a Studio launch, not pressing Play. Set by `autoopen off`.
]]
local SETTING_AUTO_OPEN = "autoOpen"
local SETTING_PLAYTESTS = "playtestsEnabled"
-- Whether the panel opens during a playtest. Absent means off: Studio hides the
-- editor's panel while a test runs, and a second one appearing over the game
-- was the complaint. `playpanel on` turns it on.
local SETTING_PLAY_PANEL = "playPanel"
-- Where that playtest panel goes: "float" (at the editor panel's size) or a
-- dock side. Set by `playpanel left|right|bottom|float`. Absent means float.
local SETTING_PLAY_DOCK = "playDock"
local PLAY_DOCKS: { [string]: Enum.InitialDockState } = {
	float = Enum.InitialDockState.Float,
	left = Enum.InitialDockState.Left,
	right = Enum.InitialDockState.Right,
	bottom = Enum.InitialDockState.Bottom,
}
-- The constellation behind the log. Absent means on.
local SETTING_BACKGROUND = "background"
-- Whether sentences typed at the prompt are sent to an agent. Absent means off:
-- it only turns on when the user runs `chat on`.
local SETTING_CHAT = "chatEnabled"
local SETTING_WIDGET_SIZE = "widgetSize"
local SETTING_WIDGET_TRACE = "widgetTrace"

-- Enough to cover a close and the launch after it, without growing forever.
local TRACE_LIMIT = 24


--[[
	A fresh id per plugin load, which in practice means one per Studio window.

	This was originally persisted with `plugin:SetSetting`, on the reasoning that a
	stable id keeps reconnects mapping to the same session. That is wrong as soon
	as the user opens a second window: plugin settings live in one file shared by
	every Studio process, so both windows announce the same id, and the server
	treats the second connection as the first one reconnecting -- closing the
	original stream and making it impossible to address the two places separately.

	Held in memory instead. A reconnect within one load (the SSE stream hits its
	30-minute cap) reuses this id, and `plugin.Unloading` detaches cleanly on
	reload, so ghost entries do not accumulate.
]]
local SESSION_ID = HttpService:GenerateGUID(false)

local function studioId(): string
	return SESSION_ID
end

--[[
	Whether this copy of the plugin can reach the bridge at all.

	Pressing Play loads the plugin into the playtest's DataModels as well as the
	editor's, and HttpService refuses every request from a client one: "Http
	requests can only be executed by game server". The transport read that as a
	dropped connection and retried forever, filling the console with red while
	nothing was actually wrong.

	The editor session and the play session's server can both connect and are
	worth connecting -- addressing a running server is useful. The client half
	simply says so once and stops.
]]
local function canConnect(): (boolean, string?)
	if RunService:IsEdit() or RunService:IsServer() then
		return true, nil
	end
	--[[
		The wording names the fix, because the symptom is indistinguishable
		from a broken server: a user watching this window during a playtest
		sees a console that logs nothing while tools plainly work, and has no
		way to guess that the activity is in a different view of the same
		Studio. Reported once here and again as the strip's caption, since
		one line scrolled off the top is easy to miss.
	]]
	return false,
		"client view of a playtest \u{2014} Studio forbids client sessions from making HTTP "
			.. "requests, so this panel cannot reach the bridge itself. It is MIRRORING "
			.. "the playtest's server session instead, so the log and the strip below "
			.. "are live. Switch to the Server view (Test tab, Current: Server) for the "
			.. "session that is actually connected."
end

-- First thing, before any handler or the transport can log: the buffer only
-- holds what was printed after it subscribed, so every line ahead of this call
-- is unrecoverable. This runs even in a client session that will never connect,
-- since the console tool reads it and connectivity is a separate question.
LogBuffer.start()
ClientRelay.startDiagnostics()

local storedPort = plugin:GetSetting(SETTING_PORT)
if typeof(storedPort) == "number" then
	Config.setPort(storedPort)
end

Playtest.setup(function()
	return plugin:GetSetting(SETTING_PLAYTESTS)
end, function(value)
	plugin:SetSetting(SETTING_PLAYTESTS, value)
end)

Transport.setForcePoll(plugin:GetSetting(SETTING_FORCE_POLL) == true)

Session.register()
ClientRelay.register()
Discover.register()
Debug.register()
Instances.register()
Perf.register(plugin)
Playtest.register()
Capture.register()
Assets.register()
Character.register()
Geometry.register()
Generate.register()
Terrain.register()
World.register()
Spatial.register()
Audio.register()
Exec.register()
Viewport.register()
Scripts.register()
Sync.register()
Analysis.register()
Input.register()
Device.register()
Data.register()
Api.register()

--[[
	The toolbar button.

	The icon has to be an uploaded asset: `CreateButton` takes a content string,
	and the only ones Studio resolves are `rbxassetid://` for uploaded images and
	`rbxasset://` for files that ship inside Studio itself. A path to something in
	this repository is not one of them, which is why the mark in `assets/` has to
	go through an upload before it can appear here.

	It used to borrow `textures/ui/common/robux.png` -- a Robux coin, sitting in
	the toolbar next to a plugin that has nothing to do with purchases.
]]
local toolbar = plugin:CreateToolbar("rbx-studio")
local button = toolbar:CreateButton(
	"rbx-studio",
	"Show the rbx-studio console",
	-- The image inside the uploaded Decal (134859918773857), not the Decal:
	-- a button needs the texture id, and the Decal id draws nothing.
	"rbxassetid://116122341825117"
)
button.ClickableWhenViewportHidden = true

--[[
	The panel, opened and sized the way the user last left it -- in EVERY
	DataModel, which is the whole point.

	Pressing Play loads this plugin again into the playtest's DataModels, and a
	dock widget belongs to the DataModel that created it: the editor's is hidden
	along with the editor's view, and the playtest's is a brand new widget that
	Studio brings up closed and at the default size. So the panel vanished on
	every playtest and came back, when the user re-opened it from the toolbar,
	as a 560x320 float with whatever size they had chosen thrown away.

	Studio's own restore does not cross that boundary, so the preference is kept
	here instead and applied AFTER the widget exists. Written only from the
	editor session -- see below -- so a playtest starting or ending can never
	record a decision the user did not make.

	It used to be passed as `overrideEnabledRestore` instead, and that cost the
	panel its position. That flag does not only override the remembered Enabled:
	the widget comes back with `HostWidgetWasRestored` false, so Studio drops the
	whole saved layout with it and builds the widget from `InitialDockState` --
	Float, in the middle of the screen. Docking it lasted exactly as long as the
	session, and every reopened place, every playtest and every plugin reload put
	it back in the centre. Setting `Enabled` a line later says the same thing
	without throwing the layout away.
]]
local storedOpen = plugin:GetSetting(SETTING_WIDGET_OPEN)
local wantOpen = if typeof(storedOpen) == "boolean" then storedOpen else true

--[[
	`autoopen off` means this load does not put the panel on screen.

	Every DataModel, deliberately. The first version of this only covered the
	playtest, on the reading that a window over the game view was the complaint
	-- but a panel that reappears every time a place is opened is the same
	complaint arriving through the other door, and one switch for "open yourself"
	is easier to hold in your head than two.

	Read here rather than acted on later because a dock widget's initial state is
	fixed when it is created: bringing it up and hiding it again would flash a
	window on screen, which is the thing being asked for less of. `widgetOpen` is
	left exactly as it was, so turning this back on restores the panel to however
	it was last left rather than to a default.
]]
local chat = plugin:GetSetting(SETTING_CHAT) == true

local storedAutoOpen = plugin:GetSetting(SETTING_AUTO_OPEN)
local autoOpen = if typeof(storedAutoOpen) == "boolean" then storedAutoOpen else true
if not autoOpen then
	wantOpen = false
end

local floatWidth, floatHeight = 560, 320
local storedSize = plugin:GetSetting(SETTING_WIDGET_SIZE)
if typeof(storedSize) == "table" then
	local saved = storedSize :: { [string]: any }
	local x, y = tonumber(saved.x), tonumber(saved.y)
	-- Guarded against nonsense: a zero or absurd size saved from a docked or
	-- mid-teardown widget would otherwise be unrecoverable without clearing
	-- settings by hand.
	if x ~= nil and y ~= nil and x >= 360 and y >= 200 and x <= 4000 and y <= 4000 then
		floatWidth, floatHeight = math.floor(x), math.floor(y)
	end
end

--[[
	One id per DataModel, because a playtest runs three of this plugin at once.

	Pressing Play loads it again into the playtest's server DataModel and again
	into its client one, and both used to ask Studio for a widget under the SAME
	id as the editor's. Studio keeps one saved layout per id, so three widgets
	were writing and reading one slot at the same moment -- which is why the
	panel came up docked roughly one test in five and floating in the middle the
	rest of the time, with nothing about the place or the plugin having changed.

	Separate ids give each its own memory, so a playtest can never write over
	where the user put the editor's panel.
]]
--[[
	Measured again (Studio 0.746): the editor's panel keeps its dock across a
	playtest. Studio hides it while the test runs (still Enabled, still sized)
	and puts it back in the same tab on Stop. A test's own panel cannot take
	that dock: sharing the editor's id gave a 0x0 widget that RequestRaise and
	an Enabled toggle could not show. So ids stay separate, and the test's
	panel is off unless `playpanel on`.

	Measured once more (Studio 0.747): a playtest panel's id must be NEW every
	test. Whatever the user does with it during a test, Studio saves that id's
	layout as a small 248x326 float, and from then on restores it -- ignoring
	the dock side and size asked for. That was the "undocks / shrinks on Play"
	bug. A fresh id is never restored, so the side and size below apply.
]]
local widgetId = "StudioMCP_Console"
if not RunService:IsEdit() then
	widgetId = string.format(
		"StudioMCP_Console_%s_%s",
		if RunService:IsServer() then "Server" else "Client",
		HttpService:GenerateGUID(false)
	)
end

--[[
	The play view's own panel stays shut, because Studio will not place it.

	A playtest's client DataModel gets a widget like any other, and it is the one
	that ends up on screen over the game. It cannot be docked: measured, it asked
	Studio for `Left` with nothing saved to override it -- `restored=false` -- and
	came back 273x317 in the middle of the screen anyway. A widget's position also
	cannot be set after it exists, so there is no second attempt to make.

	It has nothing to show either. The client half cannot make HTTP requests, so
	it never connects; all it ever said was to switch to the Server view.

	So it is created and left closed. The toolbar button still opens it for
	anyone who wants it there, and the editor's panel -- the one that docks
	properly -- is untouched.
]]
local isPlayClient = not RunService:IsEdit() and not RunService:IsServer()
local playPanel = plugin:GetSetting(SETTING_PLAY_PANEL) == true
--[[
	With `playpanel on`, both playtest halves open their panel. Play shows the
	CLIENT view, so opening only the server's left the panel looking closed the
	moment Play was pressed; the client's panel mirrors the server's log.
]]
local openOnLoad = if RunService:IsEdit() then wantOpen else playPanel
local storedDock = plugin:GetSetting(SETTING_PLAY_DOCK)
local playDock = if typeof(storedDock) == "string" and PLAY_DOCKS[storedDock] then storedDock else "float"

local widget = plugin:CreateDockWidgetPluginGuiAsync(
	widgetId,
	DockWidgetPluginGuiInfo.new(
		-- Only ever used the first time an id is seen, before Studio has a
		-- layout of its own to restore -- which, for a playtest's fresh id, is
		-- every time.
		if RunService:IsEdit() then Enum.InitialDockState.Float else PLAY_DOCKS[playDock],
		openOnLoad,
		-- Off in the editor, so the saved open state survives. On in a
		-- playtest, where `playpanel` decides.
		not RunService:IsEdit(),
		floatWidth,
		floatHeight,
		360,
		200
	)
)
widget.Title = "rbx-studio"

--[[
	Ours is the enabled state that crosses into a playtest DataModel, so it is
	applied here rather than trusted to Studio's restore. Only when it disagrees:
	assigning the value it already holds is free, but the check keeps this from
	looking like the thing that opens the panel.
]]
if widget.Enabled ~= openOnLoad then
	widget.Enabled = openOnLoad
end

--[[
	Remember what the user does with the panel, from the editor only.

	The editor session is the one whose Enabled and size changes are actually
	the user's: a playtest DataModel's widget is created, shown and destroyed by
	Studio around the test, and letting those transitions write would persist a
	"closed" the user never asked for -- reintroducing the bug through the back
	door.
]]
--[[
	Whether the panel is being closed BY THE USER, as opposed to by Studio.

	Set only for the moment the toolbar button toggles the widget, which is the
	one close this plugin can attribute with certainty.
]]
local closingByHand = false

--[[
	A breadcrumb trail across sessions, so this stops being guesswork.

	Two fixes for "the panel does not open any more" were shipped on inference
	rather than observation, and this is what finally settled it. Closing a place
	traces as:

		load open=true / enabled=false / plugin.Unloading / widget.Destroying

	all within the same second. So both teardown signals DO fire, and promptly --
	the opposite of what the second fix was written to work around.

	The reason that fix looked like it failed is duller and worth remembering: a
	`false` written by an older build is sticky. Nothing writes `true` again
	until the panel is opened by hand, so a stored close outlives the bug that
	stored it and makes the next fix look broken too.

	The trail is kept because this bug has now been misdiagnosed twice, and
	twenty-four rows is a cheap price for never having to guess at it again. It
	also shows the X could be honoured through Unloading -- deliberately not
	done, since attribution cannot regress and inference has twice.
]]
local function trace(what: string)
	local ok, existing = pcall(function()
		return plugin:GetSetting(SETTING_WIDGET_TRACE)
	end)
	local rows: { string } = if ok and typeof(existing) == "table" then existing :: { string } else {}
	table.insert(rows, string.format("%d %s", os.time(), what))
	while #rows > TRACE_LIMIT do
		table.remove(rows, 1)
	end
	pcall(function()
		plugin:SetSetting(SETTING_WIDGET_TRACE, rows)
	end)
end

--[[
	Set the moment the plugin starts to unload.

	`persistSize` checked a variable of this name that was never declared, so it
	read as nil and the guard never applied. A widget that is being torn down
	reports whatever size it collapses through, and only the minimum-size check
	stood between that and the saved layout.
]]
local unloading = false

if RunService:IsEdit() then
	trace(string.format("load open=%s", tostring(storedOpen)))

	plugin.Unloading:Connect(function()
		unloading = true
		trace("plugin.Unloading")
	end)
	widget.Destroying:Connect(function()
		trace("widget.Destroying")
	end)

	--[[
		Only a close this plugin performed is remembered.

		Opening is recorded at once -- nothing but a user opens a panel, so a
		`true` is always genuine. A `false` is the dangerous one, because Studio
		disables the widget while tearing a place down and that is
		indistinguishable, from in here, from the user clicking the X. Guessing
		wrong writes a close nobody performed, and once `false` is stored the
		panel never opens again until it is opened by hand -- which is exactly
		the bug people report, twice now after a "fix".

		So the guessing is over. The toolbar button is the one close this code
		performs itself, and it is the only one written down. Closing the panel
		with the X is not persisted, so it will be back on the next launch.
		That is a deliberate trade: a panel that reappears when you did not want
		it is a small annoyance, and a panel that never appears again reads as a
		broken plugin.

		The trace above is what would let the X be honoured too -- if it shows a
		teardown signal that reliably beats the disable, this can use it.
	]]
	widget:GetPropertyChangedSignal("Enabled"):Connect(function()
		if widget.Enabled then
			trace("enabled=true -> save true")
			plugin:SetSetting(SETTING_WIDGET_OPEN, true)
			return
		end
		if closingByHand then
			trace("enabled=false byHand -> save false")
			plugin:SetSetting(SETTING_WIDGET_OPEN, false)
			return
		end
		-- Studio's doing, or the X. Either way, not written down.
		trace("enabled=false ignored")
	end)

	-- Only a real, sane size, and only while the panel is up: a hidden or
	-- collapsing widget reports sizes that are not a choice.
	local function persistSize(): boolean
		local size = widget.AbsoluteSize
		if unloading or not widget.Enabled or size.X < 360 or size.Y < 200 then
			return false
		end
		plugin:SetSetting(SETTING_WIDGET_SIZE, { x = math.floor(size.X), y = math.floor(size.Y) })
		return true
	end

	--[[
		Debounced. AbsoluteSize changes on every pixel of a drag, and each
		SetSetting rewrites the plugin's whole settings file on disk -- dozens of
		writes a second for as long as the user is resizing. Only the size they
		let go at is worth keeping.
	]]
	local resizeGeneration = 0
	widget:GetPropertyChangedSignal("AbsoluteSize"):Connect(function()
		resizeGeneration += 1
		local mine = resizeGeneration
		task.delay(0.5, function()
			if mine == resizeGeneration then
				persistSize()
			end
		end)
	end)

	--[[
		Seed from the size Studio has already restored, rather than waiting for
		a resize that may never come.

		Without this the setting stays empty until the user happens to drag the
		panel's edge, so the first playtest inherits the 560x320 default and the
		window visibly shrinks -- which is the same complaint as it vanishing,
		one step later. Studio settles the geometry a few frames after the widget
		is created and fires no change event for it, so it is polled briefly and
		then left alone.
	]]
	task.defer(function()
		for _ = 1, 40 do
			if persistSize() then
				return
			end
			task.wait(0.1)
		end
	end)
end

local currentStatus: Transport.Status = "disconnected"

local function refreshMeta()
	Console.setStatus(
		currentStatus,
		-- Plain words: "sse" and a build hash meant nothing at a glance. The build
		-- is still in the log and in `status`. How it is connected only means
		-- something while it is.
		string.format("Port %d", Config.getPort())
			.. (if currentStatus ~= "connected"
				then ""
				elseif Transport.getMode() == "sse" then " \u{00B7} Live stream"
				else " \u{00B7} Polling")
	)
	button:SetActive(currentStatus == "connected")
end

local connect: () -> ()

Console.mount(widget, {
	onReconnect = function()
		Console.log("info", "reconnect requested")
		Transport.stop()
		task.wait(0.2)
		connect()
	end,
	onClear = function()
		Console.clear()
	end,
	onTheme = function(id)
		plugin:SetSetting("theme", id)
	end,
	onSubmit = function(line)
		Commands.run(line)
	end,
	onComplete = function(prefix)
		return Commands.complete(prefix)
	end,
	onSuggest = function(prefix)
		return Commands.suggest(prefix)
	end,
})

--[[
	What the command line cannot reach on its own.

	`plugin:SetSetting` is unavailable inside a ModuleScript, and the transport's
	lifecycle lives here rather than in the console, so the handful of commands
	that need either are handed a function instead of a dependency.
]]
Commands.setup({
	reconnect = function()
		Console.log("info", "reconnect requested")
		Transport.stop()
		task.wait(0.2)
		connect()
	end,
	savePort = function(value)
		plugin:SetSetting(SETTING_PORT, value)
	end,
	autoOpen = function()
		return autoOpen
	end,
	saveAutoOpen = function(value)
		-- The live copy moves too, so `autoopen` with no argument reports what
		-- was just set rather than what the session started with.
		autoOpen = value
		plugin:SetSetting(SETTING_AUTO_OPEN, value)
	end,
	playPanel = function()
		return playPanel
	end,
	saveTheme = function(id)
		plugin:SetSetting("theme", id)
	end,
	background = function()
		return Backdrop.isEnabled()
	end,
	saveBackground = function(value)
		Backdrop.setEnabled(value)
		plugin:SetSetting(SETTING_BACKGROUND, value)
	end,
	savePlayPanel = function(value)
		playPanel = value
		plugin:SetSetting(SETTING_PLAY_PANEL, value)
	end,
	playDock = function()
		return playDock
	end,
	savePlayDock = function(value)
		playDock = value
		plugin:SetSetting(SETTING_PLAY_DOCK, value)
	end,
	chat = function()
		return chat
	end,
	saveChat = function(value)
		chat = value
		plugin:SetSetting(SETTING_CHAT, value)
	end,
	status = function()
		return currentStatus
	end,
	studioId = studioId,
})

Console.setPromptChat(chat)

-- Sync reports what it changed in the log; handed a function rather than the
-- console itself, for the same reason `Commands` is.
Sync.setup(function(level, message, detail)
	Console.log(level :: any, message, detail)
end)

--[[
	Keeps the prompt row showing what Studio has selected.

	`Selection.SelectionChanged` is the event the panel was missing. Everything
	about the selection was previously available only on demand, through
	`studio_status`, which answers an agent's question but not the user's: they
	are the one typing "make this bigger", and the word is only safe to type if
	they can see what it means without leaving the panel.

	Debounced through a generation counter rather than a timer handle, the same
	way `recordCall` schedules its summary. Drag-selecting a group in the
	viewport fires this once per instance added -- dozens of times in a second
	-- and re-rendering a label on every one of them is work nobody sees.
]]
local selectionGeneration = 0

local function describeSelection(): string
	local picked = Selection:Get()
	if #picked == 0 then
		return ""
	end
	if #picked == 1 then
		-- The name alone. The class is in the Properties panel and the path is
		-- in the Explorer; what this line is for is confirming WHICH thing.
		return string.format("\u{25A3} %s", picked[1].Name)
	end
	return string.format("\u{25A3} %d selected", #picked)
end

local function watchSelection()
	Selection.SelectionChanged:Connect(function()
		selectionGeneration += 1
		local mine = selectionGeneration
		task.delay(0.12, function()
			if selectionGeneration ~= mine then
				return
			end
			-- Guarded: an instance can be destroyed between the event and this
			-- running, and reading `.Name` on it throws.
			local ok, text = pcall(describeSelection)
			Console.setSelection(if ok then text else "")
		end)
	end)
	Console.setSelection(describeSelection())
end

-- Only in the editor. A playtest session has its own Selection service that
-- nobody is clicking in, and the client view cannot reach the panel at all.
if RunService:IsEdit() then
	watchSelection()
end

--[[
	The log, picked up where the last copy of this plugin left it.

	Restored before the banner below rather than after it, so the carried rows
	read as what they are -- what was on screen a moment ago -- with this
	session's first line underneath them instead of buried in the middle.

	Every session reads; only the editor writes. See `History` for why.
]]
History.attach(plugin, Console.snapshot)
local carried = History.restore()
if #carried > 0 then
	Console.restore(carried)
	Console.log(
		"dim",
		string.format("carried %d line%s over", #carried, if #carried == 1 then "" else "s"),
		if RunService:IsEdit() then "from the last session" else "from the editor"
	)
end

if RunService:IsEdit() then
	History.start()
	plugin.Unloading:Connect(function()
		History.stop()
		-- The loop cannot save what happens after it has stopped, and closing
		-- Studio is exactly when the last few rows matter most.
		History.flush()
	end)
end

--[[
	The playtest halves, joined.

	The server half can reach the bridge and sees every command; the client half
	is the one Studio actually shows during a playtest and can reach nothing. So
	the server relays its console events and the client replays them, which is
	the only way the panel in front of the user reacts to the work being done.

	Note which side sets the observer: only the SERVER. The client replays
	events through the same `Console` functions, and if it were also observing
	it would echo each one straight back into the channel.
]]
if RunService:IsEdit() then
	-- The only observer the edit session needs: every logged row marks the
	-- stored copy stale, and the save loop above decides when to write it.
	Console.setObserver(function()
		History.touch()
	end)
elseif Mirror.isPlaytestServer() then
	Mirror.startServer()
	Console.setObserver(function(kind, arguments)
		Mirror.send(kind, arguments)
	end)
	-- The channel itself stays shut until `onStatus` reports the connection;
	-- see `Mirror.open`.
elseif Mirror.isPlaytestClient() then
	Console.setMirroring(true)
	Mirror.startClient(function(kind, arguments)
		if kind == "log" then
			local level, message, detail = arguments[1], arguments[2], arguments[3]
			if typeof(level) == "string" and typeof(message) == "string" then
				local ms = arguments[4]
				Console.log(
					level :: any,
					message,
					if typeof(detail) == "string" then detail else nil,
					if typeof(ms) == "number" then ms else nil
				)
			end
		elseif kind == "beginCall" then
			local title, callKind = arguments[1], arguments[2]
			if typeof(title) == "string" and typeof(callKind) == "string" then
				Console.beginCall(title, callKind)
			end
		elseif kind == "recordCall" then
			local ok, milliseconds = arguments[1], arguments[2]
			if typeof(ok) == "boolean" and typeof(milliseconds) == "number" then
				Console.recordCall(ok, milliseconds)
			end
		end
	end)
end

Console.log("info", string.format("rbx-studio v%s", Config.PLUGIN_VERSION), "build " .. Config.BUILD_ID)
Console.log("dim", string.format("place: %s (%d)", game.Name, game.PlaceId))

local function onStatus(status: Transport.Status, detail: string?)
	local previous = currentStatus
	currentStatus = status
	refreshMeta()

	-- Only narrate transitions. The transport re-reports its state on every
	-- reconnect attempt, and echoing an unchanged status would bury real events.
	if status == previous and detail == nil then
		return
	end

	if status == "connected" then
		Console.log(
			"ok",
			string.format("connected to localhost:%d", Config.getPort()),
			if detail then "(" .. detail .. ")" else nil
		)
		-- After the row, not before it: this session's own arrival is not news
		-- to the client view, which announced its own a moment ago.
		Mirror.open()
	elseif status == "connecting" then
		Console.log("dim", string.format("connecting to localhost:%d...", Config.getPort()))
	else
		Console.log("error", "disconnected", detail)
	end
end

--[[
	Runs each command on its own task. Handlers may yield -- `UpdateSourceAsync`
	and any `*Async` call does -- and serialising them would let one slow edit
	stall every other request on the stream.
]]
--[[
	Commands that run without a line in the log.

	`sync watch` asks what changed twice a second for as long as it runs, and
	`sync.log` exists to print a line of its own. Logging either call would bury
	everything else the panel shows under a heartbeat nobody needs to see.
]]
local QUIET: { [string]: boolean } = {
	["sync.changes"] = true,
	["sync.log"] = true,
	["sync.shape"] = true,
	["sync.revisions"] = true,
}

local function onCommand(id: string, op: string, params: { [string]: any }?, deadlineMs: number?)
	-- A sync op can also ask to be quiet: `watch` runs the same scans a manual
	-- sync does, and logging each would print a heartbeat. What a watch
	-- actually changes is still logged, by `sync.apply` and `sync.log`.
	-- The server's own polling while a stop settles is not an agent call: it
	-- printed five or six "Wait for the playtest to stop" rows per stop.
	local stopPoll = op == "playtest.control" and params ~= nil and params.waitingForStop == true
	if
		QUIET[op]
		or stopPoll
		or (string.sub(op, 1, 5) == "sync." and params ~= nil and params.quiet == true)
	then
		task.spawn(function()
			Transport.sendResult(Dispatch.invoke(id, op, params, deadlineMs))
		end)
		return
	end
	task.spawn(function()
		local startedAt = os.clock()
		--[[
			Named for what it does, not for how it travels. `script.edit` on
			ServerScriptService.Systems.KillBrick reads as "Edit KillBrick",
			which is the thing someone watching actually wants to know; the wire
			name is kept alongside so the log still maps onto the protocol when
			something needs debugging.
		]]
		local title = Phrase.of(op, params)
		--[[
			Announced synchronously, unlike the logging below.

			Deferring this looked like free latency and was not. `beginCall` sets
			two labels and some fields -- it never touches the RichText log, which
			is where the cost actually is -- and deferring it let a call that
			finished inside one frame record its result before the call had been
			announced, so the bar on the trace lost the name it was supposed to
			carry. A microsecond is not worth an ordering hazard.
		]]
		Console.beginCall(title, Phrase.kindOf(op, params))

		local result = Dispatch.invoke(id, op, params, deadlineMs)
		local milliseconds = (os.clock() - startedAt) * 1000

		--[[
			The answer goes out before the console hears about it.

			This used to be the last line of the function, which put a
			`table.concat` of three hundred strings, a RichText relayout of the
			whole log, two `Instance.new` calls and a forty-bar relayout in front
			of the reply on its way back to the agent. None of that is work the
			caller asked for, and all of it was being billed to the round trip
			this project measures. Drawing happens below, on time the agent is no
			longer waiting for.
		]]
		Transport.sendResult(result)

		local elapsed = Console.durationText(milliseconds)
		Console.recordCall(result.ok, milliseconds)

		if result.ok then
			Console.log("reply", title, elapsed, milliseconds)
		else
			local err = result.error
			Console.log(
				"error",
				string.format("%s failed: %s", title, if err then err.code else "unknown"),
				elapsed,
				milliseconds
			)
			if err and err.message then
				Console.log("dim", "   " .. err.message)
			end
		end
	end)
end

--[[
	Where a peer's call ran, in the width the detail column has.

	The latency already lives there and only about fourteen characters fit
	beside a message, so this is two letters and a space rather than "playtest
	server". Which half of a playtest it was does not matter to someone reading
	the editor's log afterwards; that it was not the editor does.
]]
local function peerTag(from: any): string
	if typeof(from) ~= "string" then
		return "peer"
	end
	return if from == "edit" then "edit" else "play"
end

--[[
	Bridge news that is not a command.

	Kept deliberately narrow: an unknown event is ignored rather than logged,
	because a newer server talking to an older plugin is a supported situation
	and "unknown event" rows would be the only symptom of it working correctly.
]]
local function onEvent(event: { [string]: any })
	if event.event == "clients" and typeof(event.count) == "number" then
		Console.setClients(event.count, if typeof(event.list) == "table" then event.list else nil)
	elseif event.event == "cancel" and typeof(event.id) == "string" then
		-- The agent's request was cancelled; stop its command at the next step.
		Dispatch.cancel(event.id)
	elseif event.event == "agent" and event.state == "finished" then
		Console.agentFinished()
	elseif event.event == "console" and typeof(event.message) == "string" then
		--[[
			A line from an agent the panel itself started.

			Pushed rather than returned because a run lasts minutes: the request
			that started it answered immediately with "started", and everything
			after that has to arrive on the stream the plugin already holds open.
		]]
		Console.log(
			(if typeof(event.level) == "string" then event.level else "dim") :: any,
			event.message,
			if typeof(event.detail) == "string" then event.detail else nil
		)
	elseif event.event == "refused" and typeof(event.title) == "string" then
		--[[
			A call the server turned down before it reached Studio -- a misspelt
			property, a bad argument. Nothing ran here, so without this the
			panel would show no trace of the failure at all.
		]]
		local code = if typeof(event.code) == "string" then event.code else "refused"
		Console.beginCall(event.title, "read")
		Console.recordCall(false, 0)
		Console.log("error", string.format("%s refused", event.title), code)
	elseif event.event == "agent-run" then
		Console.setPromptBusy(event.state == "running")
		if event.state ~= "running" then
			Console.endTurn()
		end
	elseif event.event == "peer" and typeof(event.op) == "string" then
		--[[
			A command another session on this place just finished.

			Logged as if it had run here, because as far as the user is concerned
			it did: they pressed Play, watched the agent work, pressed Stop, and
			the panel that comes back is this one. Without this it comes back with
			a hole in it exactly the length of the playtest.

			The prism is bumped too -- `beginCall` then `recordCall`, back to
			back -- so the trace carries a bar for the call and the session
			counters count it. Nothing here reaches the transport, so a peer row
			can never be announced onwards and two sessions cannot echo forever.
		]]
		local params = if typeof(event.params) == "table" then event.params else nil
		local title = Phrase.of(event.op, params)
		local milliseconds = if typeof(event.ms) == "number" then event.ms else 0
		local ok = event.ok == true
		local detail = string.format("%s %.0fms", peerTag(event.from), milliseconds)

		Console.beginCall(title, Phrase.kindOf(event.op, params))
		Console.recordCall(ok, milliseconds)
		if ok then
			Console.log("reply", title, detail, milliseconds)
		else
			Console.log("error", string.format("%s failed", title), detail, milliseconds)
		end
	end
end

function connect()
	local allowed, reason = canConnect()
	if not allowed then
		-- Reported as standby rather than an error: nothing failed, and this
		-- session was never going to connect.
		currentStatus = "disconnected"
		Console.log("dim", "mirroring", reason)
		Console.setStatus(
			"mirroring",
			string.format("%s  build %s", "client view", Config.BUILD_ID)
		)
		Console.setCaption("mirroring the playtest server")
		return
	end
	Transport.start(studioId(), { onCommand = onCommand, onStatus = onStatus, onEvent = onEvent })
	plugin:SetSetting(SETTING_AUTOCONNECT, true)
end

button.Click:Connect(function()
	-- Flagged around the toggle so the Enabled handler knows this close is the
	-- user's, and is safe to remember. See closingByHand.
	closingByHand = widget.Enabled
	widget.Enabled = not widget.Enabled
	closingByHand = false
end)

plugin.Unloading:Connect(function()
	ClientRelay.stopDiagnostics()
	ClientRelay.stopReads()
	Analysis.stop()
	Transport.stop()
end)

--[[
	Switches this session between the push and long-poll transports.

	Registered here rather than in a handler module because it is the only
	command that has to reach back into the plugin object and the connection
	loop, both of which live in this file -- and registered THIS far down the
	file on purpose: `connect` is a forward-declared local, so a closure written
	above its declaration captures the global of that name instead, which is nil.
	That cost a session. The plugin loaded and connected perfectly, and then died
	the first time somebody asked it to switch transport.

	The reply is sent before the reconnect, and the reconnect is deferred:
	tearing the stream down inside the handler would strand the answer to the
	very call that asked for the switch, which is a confusing way to succeed.
]]
Dispatch.registerAll("studio", {
	transport = function(params: { [string]: any }): { [string]: any }
		local requested = params.mode
		if requested ~= nil and requested ~= "sse" and requested ~= "poll" then
			Dispatch.fail("BAD_PARAMS", 'transport mode must be "sse" or "poll".')
		end
		if requested == nil then
			return { mode = Transport.getMode(), forcePoll = Transport.getForcePoll(), changed = false }
		end

		local wantPoll = requested == "poll"
		if Transport.getMode() == requested and Transport.getForcePoll() == wantPoll then
			return { mode = Transport.getMode(), forcePoll = wantPoll, changed = false }
		end

		Transport.setForcePoll(wantPoll)
		plugin:SetSetting(SETTING_FORCE_POLL, wantPoll)
		task.defer(function()
			Transport.stop()
			task.wait(0.1)
			connect()
		end)
		return {
			mode = requested,
			forcePoll = wantPoll,
			changed = true,
			note = "Reconnecting on the new transport; the next call will use it.",
		}
	end,
})

refreshMeta()

-- Connect on load unless the user explicitly disconnected last session.
if plugin:GetSetting(SETTING_AUTOCONNECT) ~= false then
	connect()
else
	Console.log("warn", "auto-connect disabled — press reconnect to start")
end
