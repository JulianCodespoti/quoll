-- The editor and the file loader share this palette and these limits. An absent key inherits the user's Lua settings.
local looks = {
  { name = "Orbit", sky = "#5248af", horizon = "#87bdff", caption = "Cool glass",
    accent = "#8ea2ff", violet = "#c3a2ff", glass = "#151821", panel = "#14161e", glass_light = .34, panel_light = .26,
    bar_height = 34, bar_margin = 8, gap = 8, bar_radius = 32, panel_radius = 26, border = 2, gaps_in = 6, gaps_out = 12 },
  { name = "Pearl", sky = "#92c8eb", horizon = "#f7d4bf", caption = "Soft daylight",
    accent = "#1663c7", violet = "#824ad5", glass = "#fbfcff", panel = "#fafbff", glass_light = .18, panel_light = .12,
    dock_light = .16, text = "#16253c", dim = "#21365bd4", faint = "#243653a6", ink = "#ffffff",
    fill = "#ffffff80", fill_strong = "#1934631c", hover = "#13265613", selected = "#2853a81f", edge = "#13265622",
    good = "#087455", warn = "#965600", bad = "#be3044", font = "Segoe UI", bar_height = 38, bar_margin = 10,
    gap = 7, bar_radius = 13, panel_radius = 24, border = 1, gaps_in = 5, gaps_out = 10, blur = 8 },
  { name = "Ember", sky = "#833442", horizon = "#ffa568", caption = "Warm dusk",
    accent = "#ffb282", violet = "#fb7d91", glass = "#411e24", panel = "#301b23", glass_light = .14, panel_light = .14,
    text = "#fff1dc", dim = "#ffe1c9c8", ink = "#371a21", fill = "#ffcead19", bar_position = "bottom", font = "Georgia",
    bar_height = 40, bar_margin = 12, gap = 10, bar_radius = 20, panel_radius = 28, border = 3, gaps_in = 8, gaps_out = 16 },
  { name = "Carbon", sky = "#293544", horizon = "#69808a", caption = "Compact mono",
    accent = "#b9f574", violet = "#5cd9bf", glass = "#101415", panel = "#121617", glass_light = 0, panel_light = 0,
    dock_light = 0, text = "#efffe3", dim = "#d5e2d0c0", font = "Consolas", font_scale = 1.04, motion = 0,
    bar_height = 28, bar_margin = 4, gap = 4, bar_radius = 5, panel_radius = 12, border = 1, gaps_in = 3, gaps_out = 6 },
  { name = "Lagoon", sky = "#116278", horizon = "#85e6b0", caption = "Deep water",
    accent = "#65f7d4", violet = "#76c5ff", glass = "#003839", panel = "#063637", glass_light = .24, panel_light = .16,
    text = "#ebfff8", dim = "#c2f6e7c9", fill = "#a6ffeb18", ink = "#003834", bar_position = "bottom", blur = 14,
    bar_height = 36, bar_margin = 6, gap = 6, bar_radius = 10, panel_radius = 19, border = 2, gaps_in = 4, gaps_out = 8 },
  { name = "Iris", sky = "#713b9e", horizon = "#ff9bb1", caption = "Violet haze",
    accent = "#ffacd9", violet = "#c4a1ff", glass = "#3c1a50", panel = "#32163e", glass_light = .28, panel_light = .22,
    text = "#fff1ff", dim = "#fde1ffc2", fill = "#f3bfff1a", ink = "#320e35", font = "Segoe UI", blur = 18,
    bar_height = 44, bar_margin = 14, gap = 12, bar_radius = 24, panel_radius = 30, border = 3, gaps_in = 9, gaps_out = 18 },
}

local limits = {
  bar_height = {26, 64}, bar_margin = {0, 32}, gap = {0, 32}, bar_radius = {0, 32}, panel_radius = {0, 40},
  gaps_in = {0, 40}, gaps_out = {0, 64}, border = {0, 10}, blur = {0, 24},
  font_scale = {.8, 1.25}, glass_light = {0, 1}, panel_light = {0, 1}, dock_light = {0, 1}, motion = {0, 2},
}
local window = { gaps_in = true, gaps_out = true, border = true, active = true, active_to = true, inactive = true }
local positions = { left = true, center = true, right = true, game = true, other_left = true, other_center = true, other_right = true }
local colours = {}
for name in ("accent violet good warn bad text dim faint ink glass panel fill fill_strong hover selected edge active active_to inactive"):gmatch("%S+") do
  colours[name] = true
end

local function parse(raw)
  local result = { theme = {}, layout = {}, windows = {} }
  local own, preset = {}, nil
  local number = 0
  for line in (raw .. "\n"):gmatch("([^\n]*)\n") do
    number = number + 1
    if not line:match("^%s*$") and not line:match("^%s*[#;]") then
      local key, value = line:match("^%s*([%w_]+)%s*=%s*(.-)%s*$")
      local function check(ok, why)
        if not ok then error(format("appearance.ini:%d: %s %s", number, key or "line", why), 0) end
      end
      check(key, "needs name = value")
      check(not own[key], "is repeated")
      local range = limits[key]
      if key == "preset" then
        for _, look in ipairs(looks) do if value:lower() == look.name:lower() then preset = look end end
        check(preset, "is not a built-in look")
      elseif range then
        value = tonumber(value)
        check(value and value >= range[1] and value <= range[2], "must be " .. range[1] .. " to " .. range[2])
        if range[2] > 2 then check(value % 1 == 0, "must be whole") end
      elseif key == "bar_position" then check(value == "top" or value == "bottom", "must be top or bottom")
      elseif key == "font" then check(#value > 0 and #value < 128, "needs a family name")
      elseif positions[key] then
        local list = {}
        for name in value:gmatch("[^,%s]+") do list[#list+1] = name end
        value = list
      elseif colours[key] then
        check(value:match("^#%x+$") and (#value == 7 or #value == 9) or value == "accent" or value == "violet", "needs a hex colour")
        check(window[key] or value:sub(1,1) == "#", "needs a hex colour")
      else check(false, "is not an appearance setting") end
      own[key] = value
    end
  end
  local function apply(key, value)
    if positions[key] then
      local other = key:match("^other_(.*)")
      if other then
        result.layout.other = result.layout.other or {}
        result.layout.other[other] = value
      else result.layout[key] = value end
    elseif window[key] then result.windows[key] = value
    elseif limits[key] or colours[key] or key == "font" or key == "bar_position" then result.theme[key] = value end
  end
  if preset then
    result.preset = preset.name
    for k, v in pairs(preset) do apply(k, v) end
  end
  for k, v in pairs(own) do apply(k, v) end
  return result
end

-- Change just the requested lines, keeping comments, custom widgets and the rest of the file.
local function edit(raw, changes, reset)
  local lines = {}
  raw = raw:gsub("^\239\187\191", "")
  for line in (raw:gsub("\n$", "") .. "\n"):gmatch("([^\n]*)\n") do
    local key = line:match("^%s*([%w_]+)%s*=")
    if key and changes[key] ~= nil then
      lines[#lines+1] = key .. " = " .. changes[key]
      changes[key] = nil
    elseif not (key and (reset or (changes._preset and not positions[key]))) and raw ~= "" then
      lines[#lines+1] = line
    end
  end
  changes._preset = nil
  local keys = {}
  for k in pairs(changes) do keys[#keys+1] = k end
  table.sort(keys)
  for _, k in ipairs(keys) do lines[#lines+1] = k .. " = " .. changes[k] end
  return #lines > 0 and table.concat(lines, "\n") .. "\n" or ""
end
return { looks = looks, limits = limits, parse = parse, edit = edit }
