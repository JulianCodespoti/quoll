-- Element constructors. Every element is a plain table with a `kind`.
local function node(kind)
  return function(t) t = t or {}; t.kind = kind; return t end
end
row, column, grid, board = node "row", node "column", node "grid", node "board"
spacer = function(t) t = node "space" (t); t.grow = t.grow or 1; return t end
divider = node "divider"

local function valued(kind)
  return function(value, t) t = t or {}; t.kind = kind; t.value = value; return t end
end
ring, slider, graph, image = valued "ring", valued "slider", valued "graph", valued "image"

-- Playback symbols read better filled.
local filled = { play = true, pause = true, square = true, ["skip-forward"] = true, ["skip-back"] = true }
icon = function(name, t)
  t = valued "icon" (name, t)
  if t.solid == nil then t.solid = filled[name] end
  return t
end

text = function(value, t) t = t or {}; t.kind = "text"; t.value = tostring(value); return t end

-- A control-centre toggle: round icon, title, state.
tile = function(t)
  return row {
    grow = 1, gap = 11, pad = { 12, 12 }, radius = 20, fill = "fill", hover = "hover", on_click = t.on_click,
    row { width = 38, height = 38, radius = 19, justify = "center", fill = t.on and "accent" or "fill_strong",
      icon(t.icon, { size = 18, color = t.on and "ink" or "text" }) },
    column { gap = 1, grow = 1,
      text(t.title, { weight = 600 }),
      text(t.detail or (t.on and "On" or "Off"), { size = 12, color = "dim" }) },
  }
end

-- A pill button. `primary` fills it with the accent; `on` marks the chosen one of several.
button = function(label, t)
  local ink = t.color or ((t.primary or t.on) and "ink" or "text")
  return row {
    grow = t.grow, width = t.width, height = t.height or 36, pad = { t.width and 0 or 14, 0 }, radius = t.radius or 18, justify = "center", gap = 7,
    id = t.id, glide = t.glide, fill = t.fill or t.primary and "accent" or t.on and "text" or "fill_strong", hover = "hover", on_click = t.on_click,
    t.icon and icon(t.icon, { size = 15, color = ink }) or nil,
    label ~= "" and text(label, { weight = 600, color = ink }) or nil,
  }
end

format = string.format
round = function(v) return math.floor((v or 0) + 0.5) end
