-- The monitors: drag them into place, choose size, rate and scale, turn them on or off, and go back to an arrangement with one click.
-- What may leave the screen dark goes back by itself after 15 seconds, even if the shell should be gone.
local displays, clock = source.displays(), source.clock { seconds = true } -- the clock is read only while something is on trial
local chosen -- the id of the display whose settings are shown
local open -- which of its settings is spread out
local every -- whether sizes of another shape are listed too
local drag -- the one in the hand: id, how far it has been moved, and the map as it was when it was taken

local WIDTH, HEIGHT, EDGE = 316, 124, 16
local TURNS = { [0] = "Landscape", "Portrait", "Landscape, upside down", "Portrait, upside down" }

local function copy(t)
  local new = {}
  for k, v in pairs(t) do new[k] = v end
  return new
end

local function hertz(hz)
  local whole = round(hz)
  return (math.abs(hz - whole) < 0.045 and tostring(whole) or format("%.2f", hz)) .. " Hz"
end

local function size(w, h) return format("%d × %d", round(w), round(h)) end

-- As it lies on the desktop: a turned one is taller than wide.
local function wide(d) if d.turn % 2 == 1 then return d.height, d.width end; return d.width, d.height end

local function find(list, id)
  for _, d in ipairs(list) do if d.id == id then return d end end
end

local function lit(list)
  local out = {}
  for _, d in ipairs(list) do if d.on and not d.twin then out[#out + 1] = d end end
  return out
end

-- Whether a change could leave the user without a picture: one that stays on gets another signal, or none that is seen now stays as it is.
local function risky(new)
  local witness, other = false, false
  for _, n in ipairs(new) do
    local d = find(displays.list, n.id)
    if d and d.on and n.on then
      if d.width == n.width and d.height == n.height and math.abs(d.hz - n.hz) < 0.02 and d.turn == n.turn and d.twin == n.twin then witness = witness or not d.virtual
      else other = true end
    end
  end
  return other or not witness
end

local function set(list) action.display("set", list, risky(list)) end

-- Changes one display, or with a function all of them.
local function change(id, what)
  return function()
    local list = {}
    for i, d in ipairs(displays.list) do list[i] = copy(d) end
    if type(what) == "function" then what(find(list, id), list)
    else for k, v in pairs(what) do find(list, id)[k] = v end end
    set(list)
  end
end

-- All displays, of which just these are on, as they were the last time.
local function together(ids)
  local list, was = {}, action.display("recall", ids) or {}
  for i, d in ipairs(displays.list) do
    local n = copy(d)
    n.on, n.twin, n.main = false, nil, nil
    for _, id in ipairs(ids) do if id == d.id then n.on = true end end
    if n.on and was[d.id] then for k, v in pairs(was[d.id]) do n[k] = v end end
    list[i] = n
  end
  return list
end

local function turn_on(id)
  local ids = { id }
  for _, d in ipairs(displays.list) do if d.on then ids[#ids + 1] = d.id end end
  if action.display("recall", ids) then return set(together(ids)) end
  change(id, { on = true })()
end

local function round_button(name, act, t)
  t = t or {}
  return row { width = 34, height = 34, radius = 17, justify = "center", hover = "hover", on_click = act, icon(name, { size = t.size or 17, color = t.color or "dim" }) }
end

local function switch(on, act)
  return row { width = 44, height = 26, radius = 13, pad = { 3, 0 }, justify = on and "end" or "start", fill = on and "accent" or "fill_strong", hover = act and "hover" or nil,
    on_click = act, row { width = 20, height = 20, radius = 10, fill = act and "text" or "faint" } }
end

local function chip(t)
  return row { id = t.id, grow = 1, height = t.height or 34, radius = 12, justify = "center", gap = 6, fill = t.on and "text" or "fill", hover = "hover", glide = t.on and t.glide or nil, on_click = t.act,
    t.icon and icon(t.icon, { size = 15, color = t.on and "ink" or "text" }) or nil,
    t.name and text(t.name, { size = 12.5, weight = t.on and 600 or 500, color = t.on and "ink" or "text", tabular = t.tabular }) or nil,
    t.mark and row { width = 4, height = 4, radius = 2, fill = t.on and "ink" or "accent" } or nil }
end

-- ---- the map ----

-- How the desktop fits into the card.
local function fit(list)
  local l, t, r, b = 1 / 0, 1 / 0, -1 / 0, -1 / 0
  for _, d in ipairs(list) do
    local w, h = wide(d)
    l, t, r, b = math.min(l, d.x), math.min(t, d.y), math.max(r, d.x + w), math.max(b, d.y + h)
  end
  local s = math.min((WIDTH - 2 * EDGE) / (r - l), (HEIGHT - 2 * EDGE) / (b - t), 0.056)
  return { s = s, x = (WIDTH - (r - l) * s) / 2 - l * s, y = (HEIGHT - (b - t) * s) / 2 - t * s }
end

-- The main one comes first: the others are put together around it.
local function landing(list, d)
  local w, h = wide(d)
  local moved = copy(d)
  moved.x, moved.y = d.x + drag.x / drag.map.s, d.y + drag.y / drag.map.s
  local all = { moved }
  for _, o in ipairs(list) do if o.id ~= d.id then table.insert(all, o.main and 2 or #all + 1, o) end end
  return action.display("land", all, 9 / drag.map.s)
end

local function screen(d, map, list, spot, alone)
  local w, h = wide(d)
  local held = drag and drag.id == d.id
  local x, y = spot and not held and spot.x or d.x, spot and not held and spot.y or d.y
  local left, top = map.x + x * map.s + (held and drag.x or 0), map.y + y * map.s + (held and drag.y or 0)
  w, h = w * map.s - 3, h * map.s - 3
  local on = chosen == d.id
  local below = hertz(d.hz)
  for _, o in ipairs(displays.list) do if o.on and o.twin == d.id then below = "and " .. o.name end end
  return board { id = "screen " .. d.id, x = left + 1.5, y = top + 1.5, width = w, height = h, on_click = function() chosen = d.id end,
    on_move = not alone and function(dx, dy, done)
      drag = drag or { id = d.id, map = map }
      drag.x, drag.y, chosen = dx, dy, d.id
      if not done then return end
      local spots = landing(list, d)
      drag = nil
      for id, s in pairs(spots) do
        local was = find(list, id)
        if was.x ~= s.x or was.y ~= s.y then
          return change(nil, function(_, all) for _, o in ipairs(all) do if spots[o.id] then o.x, o.y = spots[o.id].x, spots[o.id].y end end end)()
        end
      end
    end or nil,
    on and row { width = w, height = h, radius = 11, fill = "accent", glide = "chosen display" } or nil,
    row { x = on and 2 or 0, y = on and 2 or 0, width = w - (on and 4 or 0), height = h - (on and 4 or 0), radius = on and 9 or 11, fill = "#232734" },
    d.picture and image(d.picture, { x = on and 2 or 0, y = on and 2 or 0, width = w - (on and 4 or 0), height = h - (on and 4 or 0), radius = on and 9 or 11 }) or nil,
    row { x = on and 2 or 0, y = on and 2 or 0, width = w - (on and 4 or 0), height = h - (on and 4 or 0), radius = on and 9 or 11, fill = "#0b0d1488" },
    -- The main one has the bar with everything on it.
    d.main and row { x = w / 2 - (h > 60 and 11 or 7), y = h > 60 and 7 or 4, width = h > 60 and 22 or 14, height = h > 60 and 3 or 2, radius = 1.5, fill = "text" } or nil,
    w > 44 and column { width = w, height = h, pad = { 5, 0 }, justify = "center", align = "center", gap = 0,
      text(d.name, { size = w < 90 and 11 or 12, weight = 600 }), h > 40 and text(below, { size = 11, color = "dim", tabular = true }) or nil } or nil,
  }
end

local function plan(list)
  local on = lit(list)
  local map = drag and drag.map or fit(on)
  local held = drag and find(on, drag.id)
  local spots = held and landing(on, held) or {}
  -- While one is in the hand there is room below the others.
  local all = { id = "map", width = WIDTH, height = HEIGHT + (held and 60 or 0) }
  if held then
    -- Where it will lie.
    local s, w, h = spots[held.id], wide(held)
    all[#all + 1] = row { id = "landing", x = map.x + s.x * map.s + 1.5, y = map.y + s.y * map.s + 1.5, width = w * map.s - 3, height = h * map.s - 3, radius = 11, fill = "fill_strong" }
  end
  for _, d in ipairs(on) do if d ~= held then all[#all + 1] = screen(d, map, on, spots[d.id], #on == 1) end end
  if held then all[#all + 1] = screen(held, map, on, spots[held.id]) end
  return board(all)
end

-- Those that are off wait below the map; a click turns one on, where it was before.
local function waiting(list)
  local out = { gap = 6, columns = 2 }
  for _, d in ipairs(list) do
    if not d.on then
      out[#out + 1] = row { id = "off " .. d.id, gap = 8, height = 34, pad = { 12, 0 }, radius = 14, fill = "fill", hover = "hover", on_click = function() chosen = d.id; turn_on(d.id) end,
        icon("power", { size = 14, color = "faint" }), text(d.name, { size = 12.5, grow = 1, color = "dim" }) }
    end
  end
  return #out > 0 and grid(out) or nil
end

-- ---- the settings of one ----

local function side(d, list)
  if d.twin then return "Same as " .. (find(list, d.twin) or {}).name end
  if d.main then return "Main display" end
  local m
  for _, o in ipairs(list) do if o.main then m = o end end
  if not m then return "On its own" end
  local w, h = wide(d)
  local mw, mh = wide(m)
  return d.x >= m.x + mw and "Right" or d.x + w <= m.x and "Left" or d.y + h <= m.y and "Above" or d.y >= m.y + mh and "Below" or "Beside"
end

local body = {}

function body.size(d)
  local out, more = { columns = 2, gap = 6 }, 0
  for _, m in ipairs(d.modes) do
    local same = m.width == d.width and m.height == d.height
    -- Smaller than this, not even Windows' own settings fit.
    local fits = same or math.abs(m.width / m.height - d.best_width / d.best_height) < 0.02
    if m.height >= 720 and not fits and not every then more = more + 1 end
    if m.height >= 720 and every or fits and m.height >= 720 or same then
      out[#out + 1] = chip { id = "size " .. m.width .. m.height, on = same, glide = "size", name = size(m.width, m.height), mark = m.width == d.best_width and m.height == d.best_height, tabular = true,
        act = change(d.id, function(n)
          -- The rate stays as near as the new size allows.
          local best
          for _, r in ipairs(m.rates) do if not best or math.abs(r - d.hz) < math.abs(best - d.hz) then best = r end end
          n.width, n.height, n.hz = m.width, m.height, best
          -- Windows knows how large things were at that size, or what it advises.
          n.scale = nil
        end) }
    end
  end
  if more > 0 then
    out[#out + 1] = row { id = "more sizes", grow = 1, height = 34, radius = 12, justify = "center", hover = "hover", on_click = function() every = true end, text(more .. " of another shape", { size = 12.5, color = "dim" }) }
  end
  return grid(out)
end

function body.rate(d)
  local out, near = { columns = 4, gap = 6 }, nil
  for _, m in ipairs(d.modes) do
    if m.width == d.width and m.height == d.height then
      for _, r in ipairs(m.rates) do if not near or math.abs(r - d.hz) < math.abs(near - d.hz) then near = r end end
      for _, r in ipairs(m.rates) do
        out[#out + 1] = chip { id = "rate " .. r, on = r == near, glide = "rate", name = hertz(r):gsub(" Hz", ""), tabular = true, act = change(d.id, { hz = r }) }
      end
    end
  end
  return grid(out)
end

function body.scale(d)
  local out = { columns = 4, gap = 6 }
  for _, s in ipairs(d.scales) do
    out[#out + 1] = chip { id = "scale " .. s, on = s == d.scale, glide = "scale", name = s .. "%", mark = s == d.advised, tabular = true, act = change(d.id, { scale = s }) }
  end
  return grid(out)
end

function body.turn(d)
  local out = { columns = 4, gap = 6 }
  for i, shape in ipairs { "rectangle-horizontal", "rectangle-vertical", "rectangle-horizontal", "rectangle-vertical" } do
    local t = i - 1
    out[i] = chip { id = "turn " .. t, on = d.turn == t, glide = "turn", height = 44, icon = shape, name = t * 90 .. "°", act = change(d.id, { turn = t }) }
  end
  return grid(out)
end

local function level(t)
  local covered = t.value > 14
  return slider(t.value, { id = t.id, height = 42, radius = 16, pad = { 14, 0 }, color = "text", on_change = t.act,
    icon(t.icon, { size = 17, color = covered and "ink" or "text" }), text(t.name, { grow = 1, size = 12.5, weight = 600, color = t.value > 45 and "ink" or "text" }),
    text(t.says or t.value .. "%", { size = 12.5, weight = 600, tabular = true, color = t.value > 92 and "ink" or "text" }) })
end

local function line(name, detail, right)
  return row { id = name, gap = 10, pad = { 12, 8 }, radius = 14, fill = "fill", column { gap = 1, grow = 1, text(name, { size = 12.5, weight = 600 }), text(detail, { size = 11.5, color = "dim" }) }, right }
end

function body.color(d)
  return column { gap = 6,
    line("HDR", d.hdr == nil and "The monitor does not offer it now" or d.hdr and "On" or "Off", switch(d.hdr, d.hdr ~= nil and change(d.id, { hdr = not d.hdr }) or nil)),
    d.wide ~= nil and line("Managed colours", "Every app in the monitor's true colours", switch(d.wide, function() action.display("wide", d.id, d.wide and 0 or 1) end)) or nil,
    -- Windows allows 80 to 480 nits.
    d.white and level { id = "white", icon = "sun-medium", name = "Normal white in HDR", value = round((d.white - 80) / 4), says = round(d.white) .. " nits", act = function(v) action.display("white", d.id, 80 + v * 4) end } or nil,
    d.contrast and level { id = "contrast", icon = "contrast", name = "Contrast", value = d.contrast, act = function(v) action.display("contrast", d.id, v) end } or nil,
  }
end

function body.place(d, list)
  local on = lit(list)
  local out = { gap = 6 }
  local m
  for _, o in ipairs(on) do if o.main then m = o end end
  if not d.main and not d.twin then
    out[#out + 1] = chip { icon = "star", name = "Make it the main display", act = change(d.id, function(n, all) for _, o in ipairs(all) do o.main = o == n end end) }
    -- Along the edge the two share: in line with one end, the middle or the other end, and pixel by pixel.
    local w, h = wide(d)
    local mw, mh = wide(m)
    local down = side(d, list) == "Left" or side(d, list) == "Right"
    local at, room, own = down and d.y - m.y or d.x - m.x, down and mh or mw, down and h or w
    local function to(v) return change(d.id, function(n) if down then n.y = m.y + v else n.x = m.x + v end end) end
    if side(d, list) ~= "Beside" then
      local kind = down and "align-%s-horizontal" or "align-%s-vertical"
      local ends, best = { start = 0, center = round((room - own) / 2), ["end"] = room - own }, nil
      local marks = { gap = 6 }
      for _, e in ipairs { "start", "center", "end" } do
        local here = at == ends[e] and not best
        best = best or here
        marks[#marks + 1] = chip { id = "line " .. e, on = here, glide = "line", icon = kind:format(e), act = to(ends[e]) }
      end
      out[#out + 1] = row(marks)
      local function step(name, by) return row { width = 34, height = 34, radius = 12, justify = "center", hover = "hover", on_click = to(at + by), icon(name, { size = 15 }) } end
      out[#out + 1] = row { gap = 0, radius = 12, fill = "fill", on_scroll = function(up) to(at - up * 10)() end,
        step("minus", -10), text(at == 0 and (down and "Level with the main one" or "In line with the main one") or format("%d px %s", math.abs(at), down and (at > 0 and "lower" or "higher") or (at > 0 and "to the right" or "to the left")),
          { grow = 1, justify = "center", size = 12.5, tabular = true }), step("plus", 10) }
    end
  end
  if #out == 0 then out[1] = row { height = 34, justify = "center", text(d.twin and "Windows shows one picture on both" or #on > 1 and "Drag the others to move them around it" or "There is nothing beside it", { size = 12, color = "faint" }) } end
  return column(out)
end

local function door(key, name, value)
  local on = open == key
  return row { id = "door " .. key, grow = 1, width = 139, height = 50, pad = { 12, 0 }, radius = 14, fill = on and "fill_strong" or "fill", hover = "hover", on_click = function() open, every = not on and key or nil, nil end,
    column { gap = 0, grow = 1, text(name, { size = 11, color = "dim" }), text(value, { size = 13, weight = 600, tabular = true }) },
    icon(on and "chevron-up" or "chevron-down", { size = 14, color = "faint" }) }
end

local function settings(d, list)
  local on = lit(list)
  local out = { id = "settings", gap = 6, pad = { 12, 12 }, radius = 20, fill = "fill" }
  local facts = {}
  for _, f in ipairs { d.link, d.on and d.bits > 0 and d.bits .. "-bit" or "", d.on and "" or "Off" } do if f ~= "" then facts[#facts + 1] = f end end
  -- The last one stays on.
  local last = d.on and #on + (d.twin and 1 or 0) <= 1
  out[#out + 1] = row { gap = 10, pad = { 4, 0 }, height = 40,
    column { gap = 1, grow = 1, text(d.name, { size = 14, weight = 600 }), text(table.concat(facts, " · "), { size = 12, color = "dim" }) },
    switch(d.on, not d.on and function() turn_on(d.id) end or not last and change(d.id, function(n, all)
      n.on, n.twin = not d.on, nil
      -- The next one takes over what only one can have.
      if d.main then for _, o in ipairs(all) do if o.on and not o.twin and not o.virtual then o.main, n.main = true, false; break end end end
      for _, o in ipairs(all) do if o.twin == d.id then o.twin = nil end end
    end) or nil) }
  if not d.on then return column(out) end
  if d.light then out[#out + 1] = level { id = "light", icon = "sun", name = "Brightness", value = d.light, act = function(v) action.display("light", d.id, v) end } end
  local rows = {
    { { "size", "Resolution", size(d.width, d.height) }, { "rate", "Refresh rate", hertz(d.hz) } },
    { { "scale", "Scale", d.scale and d.scale .. "%" or "Fixed" }, { "turn", "Rotation", TURNS[d.turn]:gsub(", upside down", " 180°") } },
    { { "place", "Position", side(d, list) }, { "color", "Colour", d.hdr and "HDR" or d.wide and "Managed" or "Standard" } },
  }
  for i, pair in ipairs(rows) do
    out[#out + 1] = row { gap = 6, door(table.unpack(pair[1])), door(table.unpack(pair[2])) }
    if open == pair[1][1] or open == pair[2][1] then out[#out + 1] = column { id = "body " .. open, pad = { 0, 4 }, body[open](d, list) } end
  end
  return column(out)
end

-- ---- arrangements ----

local function alike(a)
  for _, w in ipairs(a) do
    local d = find(displays.list, w.id)
    if (d and d.on or false) ~= w.on then return false end
    if w.on and (d.twin ~= w.twin or d.width ~= w.width or d.height ~= w.height or d.x ~= w.x or d.y ~= w.y or d.turn ~= w.turn or math.abs(d.hz - w.hz) > 0.1 or (w.scale and d.scale ~= w.scale) or (w.hdr ~= nil and d.hdr ~= w.hdr)) then return false end
  end
  return true
end

-- One arrangement as a small drawing.
local function drawing(list, act, forget, id, whole)
  local on, now = lit(list), alike(list)
  local w, h = 57, 42
  local l, t, r, b = 1 / 0, 1 / 0, -1 / 0, -1 / 0
  -- Those that stay dark are drawn faintly where they would be.
  whole = whole or on
  for _, d in ipairs(whole) do local dw, dh = wide(d); l, t, r, b = math.min(l, d.x), math.min(t, d.y), math.max(r, d.x + dw), math.max(b, d.y + dh) end
  local s = math.min((w - 16) / (r - l), (h - 18) / (b - t))
  local all = { id = id, height = h, radius = 14, fill = now and "fill_strong" or "fill", hover = "hover", on_click = act, on_menu = forget, on_delete = forget }
  for _, d in ipairs(whole) do
    local dw, dh = wide(d)
    all[#all + 1] = row { x = (w - (r - l) * s) / 2 + (d.x - l) * s + 0.75, y = (h - (b - t) * s) / 2 + (d.y - t) * s + 0.75, width = dw * s - 1.5, height = dh * s - 1.5, radius = 3, fill = not find(on, d.id) and "fill_strong" or now and "accent" or "faint" }
  end
  return board(all)
end

local function arrangements(list)
  local out, known, ids = { columns = 5, gap = 7 }, false, {}
  -- All of them, and each one alone, are always there.
  for _, d in ipairs(list) do if not d.virtual then ids[#ids + 1] = d.id end end
  local function offer(a, id, whole)
    known = known or alike(a)
    out[#out + 1] = drawing(a, function() set(a) end, nil, id, whole)
  end
  if #ids > 1 then
    local all = together(ids)
    local whole = lit(all)
    offer(all, "all")
    for _, id in ipairs(ids) do offer(together { id }, "only " .. id, whole) end
  end
  for i, a in ipairs(displays.saved or {}) do
    if i > 9 then break end
    known = known or alike(a)
    out[#out + 1] = drawing(a, function()
      -- One that is not connected now is left out, and one that is new stays off.
      local new = {}
      for _, d in ipairs(displays.list) do
        local n, w = copy(d), find(a, d.id)
        n.on, n.main = false, nil
        if w then for _, k in ipairs { "on", "x", "y", "width", "height", "hz", "turn", "twin", "scale", "hdr" } do n[k] = w[k] end end
        new[#new + 1] = n
      end
      if #lit(new) > 0 then set(new) end
    end, function() action.display("forget", i) end, "saved " .. i)
  end
  if not known then
    out[#out + 1] = row { id = "save", height = 42, radius = 14, justify = "center", fill = "fill", hover = "hover", on_click = function() action.display "save" end, icon("bookmark-plus", { size = 17, color = "dim" }) }
  end
  return column { gap = 6, row { pad = { 4, 0 }, text("Arrangements", { size = 12, weight = 600, color = "faint", grow = 1 }), #out > 0 and displays.saved and #displays.saved > 0 and text("Right click forgets one", { size = 11, color = "faint" }) or nil }, grid(out) }
end

local function trial()
  local left = math.max(0, displays.trial - clock.unix)
  return row { id = "trial", gap = 8, pad = { 14, 10 }, radius = 20, fill = "fill_strong",
    column { gap = 1, grow = 1, text("Keep it like this?", { weight = 600 }), text(format("Goes back in %d s", left), { size = 12, color = "dim", tabular = true }) },
    button("Back", { height = 34, on_click = function() action.display "back" end }), button("Keep", { height = 34, primary = true, on_click = function() action.display "keep" end }) }
end

return {
  view = function()
    return { gap = 7, icon("monitor", { size = 15, color = displays.trial and "accent" or "text" }), displays.trial and text(format("Keep? %d", math.max(0, displays.trial - clock.unix)), { size = 12, weight = 600, tabular = true }) or nil }
  end,

  panel = {
    width = 348,
    view = function(opened, screen)
      if opened then
        drag, open, every, chosen = nil, nil, nil, nil
        -- Asks the monitors how bright they are.
        action.display "look"
      end
      local list = displays.list
      if not list then return { row { height = 120, justify = "center", text("Looking for displays", { size = 12, color = "faint" }) } } end
      local d = chosen and find(list, chosen)
      if not d then
        -- The one the panel is open on. They are listed from left to right.
        d = lit(list)[screen] or list[1]
        chosen = d.id
      end
      return { gap = 10,
        row { gap = 2, pad = { 4, 0 }, height = 30, text("Displays", { size = 17, weight = 600, grow = 1 }),
          round_button("scan-search", function() action.display "names" end), round_button("settings", function() action.open "ms-settings:display" end) },
        displays.trial and trial() or displays.error and row { id = "error", gap = 10, pad = { 14, 12 }, radius = 20, fill = "fill", icon("circle-alert", { size = 16, color = "warn" }), text(displays.error, { size = 12.5, grow = 1, lines = 2 }) } or nil,
        column { gap = 0, radius = 20, fill = "fill", plan(list) },
        waiting(list),
        settings(d, list),
        arrangements(list) }
    end,
  },
}
