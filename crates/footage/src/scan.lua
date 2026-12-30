function widget:GetInfo()
	return { name = "Wrapped", desc = "Locate combat highlights in a replay", layer = 0, enabled = false }
end

-- A batch can follow several allied teams during the same simulation.
local teams = {TEAM_ID}
local watched = {}
local danger = {}
local lastHit = {}

local function enemy(team, other)
	return other and other ~= Spring.GetGaiaTeamID() and not Spring.AreTeamsAllied(team, other)
end

local function target(def)
	local unit = UnitDefs[def]
	local name = unit.name
	if name:match("^raptor_queen_") or name:match("^armscavengerbossv2") or name:match("^scavengerbossv4") then
		return "boss"
	end
	return unit.customParams.iscommander and "commander" or "unit"
end

local function impact(files, unit, source, kind, damage, kills)
	local x, _, z = Spring.GetUnitPosition(unit)
	if not x then return end
	local sx, sz
	if source then
		local ax, _, az = Spring.GetUnitPosition(source)
		sx, sz = ax, az
	end
	files.events:write(string.format("%d %d %d %.3f %d %d %d %s\n", Spring.GetGameFrame(), x, z, damage, kills, sx or -1, sz or -1, kind))
	return sx, sz
end

local function damaged(unit, def, victim, damage, stun, _, _, source, _, attacker)
	if stun or damage <= 0 then return end
	if watched[victim] and enemy(victim, attacker) and UnitDefs[def].customParams.iscommander then
		local hp, max = Spring.GetUnitHealth(unit)
		local x, _, z = Spring.GetUnitPosition(unit)
		if hp and x and hp > 0 and hp <= max * 0.2 and (not danger[unit] or hp / max < danger[unit].ratio) then
			danger[unit] = {team = victim, frame = Spring.GetGameFrame(), x = x, z = z, ratio = hp / max}
		end
	end
	if not watched[attacker] or not enemy(attacker, victim) then return end
	-- Health has already fallen. Subtract overkill from a lethal hit.
	local hp = Spring.GetUnitHealth(unit)
	if not hp then return end
	local lost = damage + math.min(hp, 0)
	if lost <= 0 then return end
	local kind = target(def)
	local sx, sz = impact(watched[attacker], unit, source, kind, lost, 0)
	if kind ~= "unit" then
		-- A wave can contain many identical queens. Only hits on this individual count.
		lastHit[unit] = lastHit[unit] or {}
		lastHit[unit][attacker] = {frame = Spring.GetGameFrame(), x = sx, z = sz}
	end
end

function widget:UnitDestroyed(unit, def, victim, source, _, attacker)
	danger[unit] = nil
	local hits = lastHit[unit]
	lastHit[unit] = nil
	if not def or not enemy(teams[1], victim) then return end
	local kind = target(def)
	local sx, sz
	if watched[attacker] then sx, sz = impact(watched[attacker], unit, source, kind, 0, 1) end
	if kind == "unit" then return end

	-- Record every death, including objectives this player never touched.
	local frame = Spring.GetGameFrame()
	local x, _, z = Spring.GetUnitPosition(unit)
	for team, files in pairs(watched) do
		local hit = hits and hits[team]
		local mine = attacker == team
		local age = hit and frame - hit.frame or -1
		local ax = (mine and sx) or (hit and hit.x)
		local az = (mine and sz) or (hit and hit.z)
		files.moments:write(string.format("%s %d %d %d %d %d %d %d\n",
			kind, frame, mine and 1 or 0, age, x or -1, z or -1, ax or -1, az or -1))
	end
end

function widget:Initialize()
	if not Spring.IsReplay() then return widgetHandler:RemoveWidget() end
	for _, team in ipairs(teams) do
		local path = "LuaUI/Config/" .. team .. "-"
		-- Which units there are hangs on the battle's options and tweaks.
		local units = assert(io.open(path .. "units.txt", "w"))
		for id, unit in pairs(UnitDefs) do
			units:write(string.format("%d %s %d %d\n", id, unit.name, unit.xsize, unit.zsize))
		end
		units:close()
		local files = {
			events = assert(io.open(path .. "impacts.txt", "w")),
			moments = assert(io.open(path .. "moments.txt", "w")),
			economy = assert(io.open(path .. "metal.txt", "w")),
		}
		files.moments:write(string.format("map %d %d\n", Game.mapSizeX, Game.mapSizeZ))
		watched[team] = files
	end
	-- BAR's replay gadget supplies the attacking team. Normal widget damage events omit it.
	assert(widgetHandler:RegisterGlobal("UnitDamagedReplay", damaged))
	Spring.Echo("WRAPPED scan", table.concat(teams, ","))
	Spring.SendCommands("hideinterface 1")
end

-- A skip asked for in the first moments of the playback leaves the engine
-- waiting at the game's start for good. It is asked for two seconds in, or
-- after half a minute where the engine does not pass on its own words. A game
-- that starts by itself meanwhile needs no skip.
local loaded, began = Spring.GetTimer(), nil
function widget:AddConsoleLine(line)
	-- A slow start can come after the half minute: its own word counts.
	if line:find("Beginning demo playback", 1, true) then began = Spring.GetTimer() end
end

local function underway()
	local now = Spring.GetTimer()
	if not began and Spring.DiffTimers(now, loaded) > 30 then began = now end
	return began and Spring.DiffTimers(now, began) > 2
end

local elapsed = 0
function widget:Update(dt)
	if Spring.GetGameFrame() > 0 or not underway() then return end
	elapsed = elapsed + dt
	if elapsed > 1 then
		Spring.SendCommands("skip f1")
		elapsed = 0
	end
end

local function finish(...)
	for _, files in pairs(watched) do
		files.events:close()
		files.moments:close()
		files.economy:close()
	end
	watched = {}
	Spring.Echo(...)
	Spring.SendCommands("quitforce")
end

function widget:GameFrame(n)
	if not next(watched) then return end
	-- Headless Recoil throttles every simulation frame to the requested playback speed.
	if n == 5 then
		Spring.SendCommands({"setmaxspeed 300", "setspeed 300"})
		for team, files in pairs(watched) do
			local x, _, z = Spring.GetTeamStartPosition(team)
			if x and x >= 0 and z >= 0 then files.moments:write(string.format("start %d %d\n", x, z)) end
		end
	end
	if n % 30 == 0 then
		-- LuaUI shares Recoil's memory limit with the game rules: past it the
		-- battle goes another way than it did.
		local _, _, total = Spring.GetLuaMemUsage()
		if total > 1200 * 1024 and collectgarbage then collectgarbage("collect") end
		for team, files in pairs(watched) do
			local _, _, _, income = Spring.GetTeamResources(team, "metal")
			if income then files.economy:write(string.format("%d %.3f\n", n, income)) end
		end
	end
	if n == STOP_FRAME then return finish("WRAPPED scanned", n) end
	-- A respawn or transfer cannot establish that the same commander survived.
	for unit, hit in pairs(danger) do
		if Spring.GetUnitTeam(unit) ~= hit.team then
			danger[unit] = nil
		elseif n - hit.frame >= 900 then
			watched[hit.team].moments:write(string.format("close %d %d %d %.5f\n", hit.frame, hit.x, hit.z, hit.ratio))
			danger[unit] = nil
		end
	end
	if n % 900 == 0 then
		-- A search that is ended early keeps what was written out.
		for _, files in pairs(watched) do
			files.events:flush()
			files.moments:flush()
			files.economy:flush()
		end
		Spring.Echo("WRAPPED frame", n)
	end
end

function widget:GameOver(winners)
	if next(watched) then finish("WRAPPED result", Spring.GetGameFrame(), table.concat(winners, ",")) end
end
