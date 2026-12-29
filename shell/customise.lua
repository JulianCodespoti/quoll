-- A panel, not another settings program. Loaded on demand, even with an empty bar.
local page, screen, first = "Looks", "Main", 1
local m, theme, windows
local pages = {}
local function change(t) m.request = m.edit(m.raw, t) end
local function label(s, t)
  t = t or {}
  t.size, t.weight = t.size or 13, t.weight or 600
  return text(s, t)
end
local function chip(name, size, colour)
  return row { width = size, height = size, radius = size * .32, justify = "center", fill = colour or "fill_strong",
    icon(name, { size = size * .57, color = colour and "ink" or "text" }) }
end
local function segments(id, options, current, set, width)
  local r = { id = id, width = width, height = 34, radius = 12, pad = 3, gap = 2, fill = "fill_strong" }
  for _, v in ipairs(options) do
    local selected = v == current
    r[#r+1] = row { width = 0, grow = 1, height = 28, radius = 9, justify = "center", hover = "hover",
      fill = selected and "text" or nil, glide = selected and id .. "-pick" or nil, on_click = function() set(v) end,
      label(v, { size = 12, color = selected and "ink" or "dim" }) }
  end
  return row(r)
end
local function group(t)
  t.fill, t.pad, t.gap, t.radius = "fill", {16, 8}, 0, 18
  return column(t)
end
local function setting(name, control)
  return row { height = 48, gap = 12, label(name, { grow = 1 }), control }
end
local function adjust(name, key, unit)
  local range = m.limits[key]
  local value = theme[key] or windows[key] or 0
  local percent = (value - range[1]) / (range[2] - range[1]) * 100
  local function move(v, by)
    local n = range[1] + v * (range[2] - range[1]) / 100
    if by and unit ~= "%" then n = math.min(range[2], math.max(range[1], value + (by > 0 and 1 or -1))) end
    change { [key] = unit == "%" and round(n * 100) / 100 or round(n) }
  end
  local display = unit == "%" and round(value * 100) .. "%" or key == "blur" and tostring(round(value)) or round(value) .. " px"
  return row { height = 44, gap = 12, label(name, { grow = 1 }),
    slider(percent, { id = key, from = percent, width = 208, height = 26, radius = 13, line = 5, color = "accent",
      fill = "fill_strong", hover = "#00000000", on_change = move }),
    text(display, { width = 64, size = 12, tabular = true, justify = "end", color = "dim" }) }
end

-- Miniature desktops use the very same colours, edges and proportions as the full-size look.
local function card(look)
  local on = m.preset == look.name
  local bottom = look.bar_position == "bottom"
  local h, radius = round(look.bar_height / 4), look.bar_radius / 4
  local y, top = bottom and 77 - h or 6, bottom and 15 or 26
  local function shape(x, y, w, h, r, c, to)
    return row { x = x, y = y, width = w, height = h, radius = r, fill = c, fill_to = to }
  end
  local frame = board { height = 83, radius = 11, fill = look.sky, fill_to = look.horizon,
    shape(6,y,35,h,radius,look.glass), shape(54,y,22,h,radius,look.glass), shape(96,y,29,h,radius,look.glass),
    shape(10,y+3,9,h-6,2,look.accent), shape(59,y+3,12,h-6,2,look.text or "#ffffff"),
    shape(38,top+7,73,40,6,"#00000021"), shape(38,top+5,73,40,6,look.panel .. "9c"),
    shape(18,top,72,43,7,look.accent,look.violet), shape(19,top+1,70,41,6,look.panel),
    shape(24,top+6,4,4,2,look.accent), shape(30,top+6,4,4,2,look.violet),
    shape(24,top+16,17,20,3,look.accent .. "36"), shape(46,top+17,33,3,2,look.accent),
    shape(46,top+24,22,2,1,(look.text or "#ffffff") .. "90"), shape(46,top+30,28,2,1,(look.text or "#ffffff") .. "56") }
  return column { id = look.name, gap = 6, radius = 18, pad = 8, height = 152, fill = on and "accent" or "fill", hover = "hover",
    on_click = function() change { preset = look.name, _preset = true } end, frame,
    row { pad = {3,0}, gap = 4, height = 20, label(look.name, { grow = 1, color = on and "ink" or "text" }),
      on and icon("circle-check", { size = 16, color = "ink" }) or nil },
    row { pad = {3,0}, height = 15, text(look.caption, { size = 11, color = on and "ink" or "dim" }) } }
end
function pages.Looks()
  local cards = { columns = 3, gap = 12 }
  for _, look in ipairs(m.looks) do cards[#cards+1] = card(look) end
  return grid(cards)
end
function pages.Bar()
  return column { gap = 12,
    group { setting("Position", segments("edge", {"Top", "Bottom"}, theme.bar_position == "bottom" and "Bottom" or "Top",
        function(v) change { bar_position = v:lower() } end, 234)),
      adjust("Height", "bar_height"), adjust("Outer margin", "bar_margin"), adjust("Widget gap", "gap") },
    group { adjust("Bar corners", "bar_radius"), adjust("Panel corners", "panel_radius") } }
end
function pages.Style()
  local choices = { "#8ea2ff", "#6ae0ec", "#86dfad", "#ecd378", "#ffa36c", "#ff94ae", "#d6a1ff", "#ffffff" }
  if theme.ink == "#ffffff" then choices = { "#1663c7", "#007687", "#007645", "#846000", "#bd4500", "#bd275b", "#8040ba", "#16253c" } end
  local swatches = { gap = 10 }
  for _, c in ipairs(choices) do
    swatches[#swatches+1] = row { width = 25, height = 25, radius = 13, fill = c, justify = "center", hover = "hover",
      on_click = function() change { accent = c } end, c == theme.accent and icon("check", { size = 15, color = "ink" }) or nil }
  end
  return column { gap = 12,
    group { setting("Accent", row(swatches)),
      setting("Font", segments("font", {"Inter", "Segoe UI", "Georgia", "Consolas"}, theme.font, function(v) change { font = v } end, 362)),
      adjust("Text size", "font_scale", "%") },
    group { adjust("Bar glass", "glass_light", "%"), adjust("Panel glass", "panel_light", "%"), adjust("Extra blur", "blur") } }
end
function pages.Windows()
  local speed = { Off = 0, Fast = .55, Normal = 1, Slow = 1.5 }
  local selected
  for k, v in pairs(speed) do if v == theme.motion then selected = k end end
  return column { gap = 12,
    group { adjust("Inner gap", "gaps_in"), adjust("Outer gap", "gaps_out"), adjust("Focus border", "border") },
    group { setting("Motion", segments("motion", {"Off", "Fast", "Normal", "Slow"}, selected, function(v) change { motion = speed[v] } end, 312)),
      adjust("Dock glass", "dock_light", "%") },
    text("Inner gap is the space each window keeps on its side.", { color = "dim", size = 12, justify = "center" }) }
end
local function arrow(name, enabled, run)
  return row { width = 27, height = 28, radius = 9, justify = "center", hover = enabled and "hover" or nil,
    on_click = enabled and run or nil, icon(name, { size = 15, color = enabled and "text" or "faint" }) }
end
function pages.Widgets()
  local other = screen == "Other displays"
  local sides = other and (m.layout.other or {}) or m.layout
  local prefix = other and "other_" or ""
  local order, where, index = {}, {}, {}
  for _, key in ipairs { "left", "center", "right" } do
    for i, name in ipairs(sides[key] or {}) do
      order[#order+1], where[name], index[name] = name, key, i
    end
  end
  for _, name in ipairs(m.widgets) do if not where[name] then order[#order+1] = name end end
  local count = 5
  if first > #order then first = 1 end
  local list = { gap = 2 }
  for i = first, math.min(first + count - 1, #order) do
    local name = order[i]
    local side, at = where[name], index[name]
    -- Leave the displayed layout intact until validation succeeds.
    local function copy(key)
      local l = {}
      for j, n in ipairs(sides[key] or {}) do l[j] = n end
      return l
    end
    local function move(by)
      local l = copy(side)
      l[at], l[at+by] = l[at+by], l[at]
      change { [prefix .. side] = table.concat(l, ", ") }
    end
    local names = { left = "Left", center = "Centre", right = "Right" }
    local function place(v)
      if (names[side] or "Hide") == v then return end
      local edits = {}
      if side then
        local l = copy(side)
        table.remove(l, at)
        edits[prefix .. side] = table.concat(l, ", ")
      end
      for k, label in pairs(names) do
        if label == v then
          local l = copy(k)
          l[#l+1] = name
          edits[prefix .. k] = table.concat(l, ", ")
        end
      end
      change(edits)
    end
    list[#list+1] = row { id = "widget-" .. name, height = 46, gap = 4, pad = { 10, 0 }, radius = 13, fill = "fill",
      label(name:sub(1,1):upper() .. name:sub(2), { size = 12, grow = 1 }),
      arrow("chevron-up", side and at > 1, function() move(-1) end),
      arrow("chevron-down", side and at < #sides[side], function() move(1) end),
      segments("place-" .. name, {"Left", "Centre", "Right", "Hide"}, names[side] or "Hide", place, 244) }
  end
  return column { gap = 6,
    row { height = 34, segments("screen", {"Main", "Other displays"}, screen, function(v) screen, first = v, 1 end, 236), spacer(),
      arrow("chevron-left", first > 1, function() first = first - count end),
      text(format("%d / %d", (first-1)//count + 1, math.max(1, math.ceil(#order/count))), { color = "dim", tabular = true }),
      arrow("chevron-right", first + count <= #order, function() first = first + count end) },
    column(list), text("Use the arrows to reorder. Quiet widgets appear only when needed.", { size = 11, color = "dim", justify = "center" }) }
end

return { width = 526, view = function(opened, _, model)
  m, theme, windows = model, model.theme, model.windows
  if pages[opened] then page = opened end
  local undo = m.raw ~= m.original
  local body = pages[page]()
  body.id, body.height = page, 316
  return { pad = 20, gap = 14,
    row { height = 34, gap = 11, chip("palette", 34, "accent"), label("Appearance", { size = 19, grow = 1 }),
      text(m.preset or "Personal", { size = 12, color = "dim" }),
      button("Done", { width = 76, height = 31, primary = true, on_click = function() action.toggle("appearance") end }) },
    segments("nav", {"Looks", "Bar", "Style", "Windows", "Widgets"}, page, function(v) page = v end), body,
    row { height = 30, gap = 8,
      row { height = 28, radius = 9, pad = {8,0}, hover = "hover", on_click = function() m.request = m.edit(m.raw, {}, true) end,
        icon("rotate-ccw", { size = 14, color = "dim" }), label("Reset", { size = 12, color = "dim" }) },
      row { height = 28, radius = 9, pad = {8,0}, hover = undo and "hover" or nil, on_click = undo and function() m.request = m.original end or nil,
        label("Revert", { size = 12, color = undo and "text" or "faint" }) },
      text(m.error or (m.preview and "Preview only" or "Saved automatically"), { grow = 1, justify = "end", size = 12, color = m.error and "bad" or "dim" }),
      icon(m.error and "circle-alert" or m.preview and "eye" or "circle-check", { size = 15, color = m.error and "bad" or "good" }) } }
end }
