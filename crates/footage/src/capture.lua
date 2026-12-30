function widget:GetInfo()
	return { name = "Wrapped", desc = "Film replay impacts", layer = -100000, enabled = false }
end

-- Shots are ordered by simulation frame. Each seek only moves forward.
local shots = SHOTS
local length = SHOT_LENGTH
local width, height = WIDTH, HEIGHT
local index, saved = 1, 0
for _, row in ipairs(shots) do row.saved = 0 end
local shot = shots[index]
local elapsed, waiting, warmup = 0, false, 6
-- After a move to another shot's place the camera is on its way for a while:
-- where it is sent, where it was at the last draw, and the draws waited. The
-- first shot is such a move too, from wherever the game left the camera.
local aimX, aimZ, far, last, draws = nil, nil, true, nil, 0
local held = 0
local waypoint, loadedAt

local function finish(message)
	Spring.Echo("WRAPPED " .. message)
	shot = nil
	Spring.SendCommands("quitforce")
end

local function seek()
	-- Long skips starve BAR's UI update loop. Let it drain queued effects every 30 game seconds.
	waypoint = math.min(shot.start + saved, Spring.GetGameFrame() + 900)
	Spring.SendCommands("skip f" .. waypoint)
	elapsed = 0
end

function widget:Initialize()
	if not Spring.IsReplay() then return widgetHandler:RemoveWidget() end
	loadedAt = Spring.GetGameFrame()
	-- LuaUI can be reloaded between shots without restarting the simulation.
	if loadedAt > 3 then
		while shot and shot.start + length <= loadedAt do
			shot.saved = length
			index = index + 1
			shot = shots[index]
		end
		if not shot or loadedAt > shot.start then return finish("unexpected reload") end
		waypoint = loadedAt
	end
	if not ULTRA then Spring.SendCommands("hideinterface 1") end
	Spring.Echo("WRAPPED ready")
end

local function setQuality()
	-- BAR builds the options list on its first visible DrawScreen.
	local options = WG.options
	if not (options and options.applyOptionValue and options.getOptionValue) then return false end
	if not options.getOptionValue("preset") then return false end
	-- Where "ultra" is in the list depends on BAR's version.
	for _, place in ipairs({5, 4}) do
		options.applyOptionValue("preset", place)
		if Spring.GetConfigString("graphicsPreset", "") == "ultra" then return true end
	end
	return false
end

function widget:GameFrame(n)
	-- LuaUI shares Recoil's memory limit with the game rules.
	if n % 30 == 0 and collectgarbage then
		local _, _, total = Spring.GetLuaMemUsage()
		if total > 1200 * 1024 then collectgarbage("collect") end
	end
	if n % 1800 == 0 then Spring.Echo("WRAPPED frame", n) end
	if n == 3 then
		-- Absolute skips run independently of playback speed. Higher speeds cut Recoil's GC budget.
		Spring.SendCommands({"pause 1", "setspeed 1"})
		seek()
	end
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

function widget:Update(dt)
	if not shot then return end
	local f = Spring.GetGameFrame()
	elapsed = elapsed + dt
	if f == 0 and elapsed > 1 and underway() then
		Spring.SendCommands("skip f1")
		elapsed = 0
	end
	if not waypoint then return end
	if f > shot.start + saved then return finish("missed frame " .. (shot.start + saved)) end
	if f < shot.start + saved then
		if f >= waypoint then
			-- Reload retained effects only between shots and leave room for widget initialisation.
			local ui, _, total = Spring.GetLuaMemUsage()
			if f > loadedAt and total > 1024 * 1024 and total - ui < 1024 * 1024 then
				Spring.SendCommands("luaui reload")
				return
			end
			seek()
		elseif elapsed > 0.25 then
			-- A late server reply must never advance the camera twice.
			Spring.SendCommands("skip f" .. waypoint)
			elapsed = 0
		end
		return
	end

	if ULTRA and index == 1 and warmup == 5 then
		local previous = Spring.GetConfigString("graphicsPreset", "custom")
		local ok, applied = pcall(setQuality)
		if ok and applied then
			Spring.Echo("WRAPPED quality ultra")
		else
			-- A limited GPU can expose fewer presets and reject the change partway through.
			Spring.SetConfigString("graphicsPreset", previous)
			Spring.Echo("WRAPPED quality default")
		end
		Spring.SendCommands("hideinterface 1")
		-- BAR eases the camera into its place over a fifth of a second. Sent
		-- there at once, it is in place at the next draw.
		Spring.SetConfigInt("CamTransitionMode", 0)
		Spring.SetConfigFloat("CamTimeFactor", 0)
		Spring.SetConfigInt("CamSpringHalflife", 0)
	end

	-- Stay on the same side of the battle line. The final pass looks along it.
	local t = saved / (length - 1)
	local u = 0.35 * t + 0.65 * t * t * (3 - 2 * t)
	local angle = math.atan2(Game.mapSizeX / 2 - shot.x, shot.z - Game.mapSizeZ / 2)
	local range, rise, offset
	local tx, tz, tilt = shot.x, shot.z, 0
	if shot.kind == "victory" then
		-- Look across the line of fire. Keep the fight above the lower third.
		local dx, dz = shot.x - shot.sx, shot.z - shot.sz
		local distance = math.sqrt(dx*dx + dz*dz)
		if distance > 80 then
			angle = math.atan2(dz, dx)
			-- A long-range artillery hit should not zoom out to the entire map.
			local pull = math.min(0.45, 1220 / distance)
			tx, tz = tx - pull * dx, tz - pull * dz
		end
		local span = math.min(2450, distance)
		-- Descend behind the army, cross the flank, then pull back for the last win.
		if VICTORY_NUMBER == 1 then
			range, rise, offset = 2140 - 880 * u, 1490 - 770 * u, 0.74 - 0.56 * u
		elseif VICTORY_NUMBER == 2 then
			range, rise, offset = 1710 - 620 * u, 1250 - 440 * u, -0.48 + 0.78 * u
		else
			range, rise, offset = 1320 + 1010 * u, 835 + 890 * u, 0.11 - 0.54 * u
		end
		range, rise, tilt = range + 0.39 * span, rise + 0.24 * span, 0.13
	elseif shot.kind == "wide" then
		range, rise, offset = 2460 - 600 * u, 2100 - 900 * u, 0.7 - 0.54 * u
	elseif shot.kind == "damage" then
		range, rise, offset = 1320 + 360 * u, 720 + 620 * u, -0.95 - 0.63 * u
	else
		range, rise, offset = 1780 - 600 * u, 1190 - 430 * u, 0.16 - 0.7 * u
	end
	angle = angle + offset
	local x, z = tx - math.sin(angle) * range, tz + math.cos(angle) * range
	local y = math.max(0, Spring.GetGroundHeight(tx, tz)) + 35
	rise = math.max(rise, Spring.GetGroundHeight(x, z) + 180 - y)
	Spring.SetCameraState({
		mode = 0, fov = 50, rx = math.pi / 2 + math.atan2(rise, range) + tilt, ry = angle, rz = 0,
		px = x, py = y + rise, pz = z,
	}, 0)
	aimX, aimZ = x, z
	waiting = true
end

-- Whether the camera has come to rest where it was sent. A picture taken on
-- its way shows neither shot.
local function arrived()
	local x, y, z = Spring.GetCameraPosition()
	local was = last
	last, draws = {x, y, z}, draws + 1
	local near = math.abs(x - aimX) + math.abs(z - aimZ) < 30
	return near and was and math.abs(x - was[1]) + math.abs(y - was[2]) + math.abs(z - was[3]) < 0.5
end

-- Whether the engine has taken the camera to where it was sent, which it does
-- a draw later at the soonest. A picture taken before that shows the last
-- one's place.
local function there()
	local to = Spring.GetCameraState()
	local x, y, z = Spring.GetCameraPosition()
	return math.abs(x - to.px) + math.abs(y - to.py) + math.abs(z - to.pz) < 0.5
end

-- Hundreds of BAR's lights lie on top of each other where a fight is densest,
-- and burn the picture out for as long as it lasts. A picture of such a flood
-- is joined from three draws of its moment, with all the light, with little and
-- with none: every place gets as much light as its surroundings can hold.
-- Every other picture is saved as the game drew it.
local LITTLE = 0.08
-- The share of a picture burnt out that begins a flood, and that ends one.
local FLOOD, CALM = 0.12, 0.09
-- No more burnt out pictures than this are a flash, which stays as it is. The
-- brightest explosions die away in 45.
local FLASH = 60
-- The pictures a flood is taken down over, and let go over.
local FADE = 15
local floods

local VERTEX = [[
	void main() {
		gl_TexCoord[0] = gl_MultiTexCoord0;
		gl_Position = vec4(gl_Vertex.xy, 0.0, 1.0);
	}
]]
-- How burnt out each place is in the picture `none`, and with 0.15 of the light
-- added to it. Two colours of three count: lights burn yellow before white.
local BURNT = [[
	uniform sampler2D little, none;
	float burnt(vec3 c) {
		return smoothstep(0.75, 0.97, max(min(c.r, c.g), min(max(c.r, c.g), c.b)));
	}
	void main() {
		vec3 lit = vec3(0.0), dark = vec3(0.0);
		for (int i = -2; i <= 2; i++) {
			for (int j = -2; j <= 2; j++) {
				vec2 at = gl_TexCoord[0].st + vec2(i, j) * 4.0 / vec2(WIDTH.0, HEIGHT.0);
				lit += texture2D(little, at).rgb / 25.0;
				dark += texture2D(none, at).rgb / 25.0;
			}
		}
		gl_FragColor = vec4(burnt(dark), burnt(dark + (lit - dark) * 0.15 / LITTLE), 0.0, 1.0);
	}
]]
-- The mean of the map. The graphics card adds it up: read into Lua, the map of
-- every picture would be 5,000 tables.
local MEAN = [[
	uniform sampler2D map;
	void main() {
		float sum = 0.0;
		for (int x = 0; x < 48; x++) {
			for (int y = 0; y < 27; y++) {
				// Between four places, which gives the mean of the four.
				sum += texture2D(map, (vec2(x, y) + 0.5) / vec2(48.0, 27.0)).r;
			}
		}
		gl_FragColor = vec4(sum / (48.0 * 27.0));
	}
]]
-- Where all the light burns a place out, 0.15 of it is left, and less where that
-- burns too. It is less light and not a darker picture: a yellow mixed with dark
-- goes olive.
local JOIN = [[
	uniform sampler2D all, little, none, burnt, still;
	uniform float level;
	// Over a sixth of the picture's width: a narrower one shows as a ring.
	vec2 around(sampler2D map) {
		vec3 sum = vec3(0.0);
		for (int i = -4; i <= 4; i++) {
			for (int j = -4; j <= 4; j++) {
				vec2 from = vec2(i, j);
				vec2 part = 1.0 - from * from / 25.0;
				vec2 place = gl_TexCoord[0].st + from * 2.0 / vec2(96.0, 54.0);
				sum += part.x * part.y * vec3(texture2D(map, place).rg, 1.0);
			}
		}
		return level * min(1.3 * sum.xy / sum.z, 1.0);
	}
	void main() {
		vec3 full = texture2D(all, gl_TexCoord[0].st).rgb;
		vec3 dark = texture2D(none, gl_TexCoord[0].st).rgb;
		vec3 light = max(texture2D(little, gl_TexCoord[0].st).rgb - dark, 0.0) / LITTLE;
		// Worked out from so little, light is grainy. It is read off the full
		// picture wherever that can hold it.
		light = mix(full - dark, light, smoothstep(0.8, 1.0, max(full.r, max(full.g, full.b))));
		float much = around(burnt).r;
		vec2 rest = around(still);
		float strength = pow(0.15, much + 0.3 * max(rest.g - rest.r, 0.0));
		gl_FragColor = vec4(mix(full, dark + light * strength, min(4.0 * much, 1.0)), 1.0);
	}
]]

local function lights(strength)
	WG.lightsgl4.IntensityMultiplier(strength)
end

local function makeFloods()
	-- Nothing to turn down in this version of the game.
	if not (WG.lightsgl4 and WG.lightsgl4.IntensityMultiplier and os.rename) then return false end
	local function shader(fragment, places)
		local code = fragment:gsub("LITTLE", tostring(LITTLE))
		return assert(gl.CreateShader({vertex = VERTEX, fragment = code, uniformInt = places}), gl.GetShaderLog())
	end
	local made = {
		burnt = shader(BURNT, {little = 0, none = 1}),
		mean = shader(MEAN, {map = 0}),
		join = shader(JOIN, {all = 0, little = 1, none = 2, burnt = 3, still = 4}),
	}
	made.level = gl.GetUniformLocation(made.join, "level")
	local function texture(w, h, fbo)
		return assert(gl.CreateTexture(w, h, {
			min_filter = GL.LINEAR, mag_filter = GL.LINEAR,
			wrap_s = GL.CLAMP_TO_EDGE, wrap_t = GL.CLAMP_TO_EDGE, fbo = fbo,
		}))
	end
	for i = 0, 2 do made[i] = texture(width, height) end
	made[3], made[4], made[5] = texture(96, 54, true), texture(96, 54, true), texture(1, 1, true)
	return made
end

local function copy(picture)
	gl.CopyToTexture(floods[picture], 0, 0, 0, 0, width, height)
end

-- Draws the map of what is burnt out, and says how much of the picture is.
local function burnt(map, little, none)
	local share
	gl.Blending(false)
	gl.UseShader(floods.burnt)
	gl.Texture(0, floods[little])
	gl.Texture(1, floods[none])
	gl.RenderToTexture(floods[map], gl.TexRect, -1, -1, 1, 1, 0, 0, 1, 1)
	gl.UseShader(floods.mean)
	gl.Texture(0, floods[map])
	gl.RenderToTexture(floods[5], function()
		gl.TexRect(-1, -1, 1, 1, 0, 0, 1, 1)
		share = gl.ReadPixels(0, 0, 1, 1)
	end)
	gl.Texture(0, false)
	gl.Texture(1, false)
	gl.UseShader(0)
	gl.Blending(true)
	return share
end

local function save(name)
	local _, _, x, y = Spring.GetViewGeometry()
	return gl.SaveImage(x, y, width, height, "LuaUI/Config/frames/" .. name .. ".bmp")
end

-- Until it is known whether a shot is in a flash or in a flood, its pictures
-- wait under two names: as the game drew them, and taken down. This keeps the
-- ones and removes the others.
local function settle(row, flood)
	local dir = "LuaUI/Config/frames/"
	for _, name in ipairs(row.waits or {}) do
		os.remove(dir .. (flood and "flash_" or "flood_") .. name .. ".bmp")
		os.rename(dir .. (flood and "flood_" or "flash_") .. name .. ".bmp", dir .. name .. ".bmp")
	end
	row.waits = nil
end

-- How far a shot's next picture is to be taken down, from 0 to 1, should its
-- pictures be of a flood.
local function taken(row, share)
	local level, count = row.level or 0, row.count or 0
	if share > FLOOD then count = count + 1 end
	if share > (level > 0 and CALM or FLOOD) then
		-- A shot can begin in the middle of a flood.
		level = row.saved == 0 and 1 or math.min(level + 1 / FADE, 1)
	else
		level = count > FLASH and math.max(level - 1 / FADE, 0) or 0
	end
	row.level, row.count = level, level > 0 and count or 0
	return level
end

-- The name to save the picture on the screen under. There is none where the
-- game has to draw the moment again first.
local drawn = 0
local function calm(name)
	if floods == nil then floods = makeFloods() end
	if not floods then return name end
	if drawn == 0 then
		copy(0)
		if taken(shot, burnt(3, 0, 0)) == 0 then
			settle(shot, false)
			return name
		end
		if shot.count > FLASH then
			settle(shot, true)
		else
			shot.waits = shot.waits or {}
			table.insert(shot.waits, name)
			assert(save("flash_" .. name), "no picture saved")
		end
		drawn = 1
		lights(LITTLE)
		return
	elseif drawn == 1 then
		copy(1)
		drawn = 2
		lights(0)
		return
	end
	copy(2)
	burnt(4, 1, 2)
	for i = 0, 4 do gl.Texture(i, floods[i]) end
	gl.UseShader(floods.join)
	gl.Uniform(floods.level, shot.level)
	gl.Blending(false)
	gl.TexRect(-1, -1, 1, 1, 0, 0, 1, 1)
	gl.Blending(true)
	gl.UseShader(0)
	for i = 0, 4 do gl.Texture(i, false) end
	drawn = 0
	lights(1)
	return shot.waits and "flood_" .. name or name
end

function widget:DrawScreenEffects()
	if not waiting or not shot then return end
	if warmup > 0 then
		warmup = warmup - 1
		return
	end
	if far then
		if not arrived() then
			if draws > 600 then return finish("the camera did not reach its place") end
			return
		end
		far = false
	end
	-- About a second is the longest a picture waits for the camera.
	held = held + 1
	if held < 30 and not there() then return end
	held = 0
	local w, h = Spring.GetViewGeometry()
	if w ~= width or h ~= height then return finish("unexpected size " .. w .. "x" .. h) end
	local f = Spring.GetGameFrame()
	local name = string.format("%s%06d", shot.kind == "victory" and "v" or "", f)
	local ok, calmed = pcall(calm, name)
	if not ok then
		-- Without it the pictures are as the game draws them.
		Spring.Echo("Wrapped takes no flood down: " .. tostring(calmed))
		floods, drawn = false, 0
		pcall(lights, 1)
		for _, row in ipairs(shots) do settle(row, false) end
		return
	end
	if not calmed then return end
	if not save(calmed) then return finish("failed to save " .. calmed) end
	saved, elapsed, waiting = saved + 1, 0, false
	if saved % 30 == 0 then Spring.Echo("WRAPPED captured", index, saved, f) end
	-- Film every angle before advancing. On ties keep the camera in place for the next frame.
	shot.saved = saved
	-- What a shot ends in the middle of may be a flash.
	if saved == length then settle(shot, false) end
	local nextFrame, nextIndex
	if saved < length then nextFrame, nextIndex = shot.start + saved, index end
	for i, row in ipairs(shots) do
		local frame = row.start + row.saved
		if row.saved < length and (not nextFrame or frame < nextFrame) then
			nextFrame, nextIndex = frame, i
		end
	end
	if not nextIndex then return finish("complete") end
	if nextIndex ~= index then
		warmup = nextFrame > f + 1 and 6 or 1
		far, last, draws = true, nil, 0
	end
	index, shot = nextIndex, shots[nextIndex]
	saved = shot.saved
	if nextFrame > f then seek() end
end
