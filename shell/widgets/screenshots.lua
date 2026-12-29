-- The latest screenshots, to copy, drag into another window, or delete. A new one is offered on the bar for
-- a moment; Alt+Shift+S opens them at any time.
local shots, clock = source.screenshots(), source.clock()
local copied -- the one copied last

local function age(at)
  local m = math.max(0, (clock.unix - at) // 60)
  -- Days begin at midnight.
  local days = (m - clock.hour * 60 - clock.minute + 1439) // 1440
  if m < 1 then return "Just now" elseif m < 60 then return m .. " min ago" elseif days < 1 or m < 360 then return m // 60 .. " h ago"
  elseif days < 2 then return "Yesterday" end
  return days .. " days ago"
end

local function small(name, act, tint)
  return row { width = 26, height = 26, radius = 13, justify = "center", hover = "hover", on_click = act, icon(name, { size = 14, color = tint or "dim" }) }
end

local function shot(s)
  local done = copied == s.path
  local function copy() copied = s.path; action.screenshot("copy", s.path) end
  return column { id = s.path, gap = 4,
    row { width = 153, height = 96, radius = 14, fill = "fill", hover = "hover", justify = "center", on_click = copy, on_menu = function() action.open(s.path) end, drag = s.path,
      s.picture and image(s.picture, { width = 153, height = 96, radius = 14 }) or icon("image", { size = 20, color = "faint" }) },
    row { gap = 0, pad = { 4, 0 },
      text(done and "Copied" or age(s.at), { size = 12, grow = 1, color = done and "good" or "dim" }),
      small(done and "check" or "copy", copy, done and "good" or nil),
      small("trash", function() action.screenshot("delete", s.path) end) } }
end

return {
  view = function()
    local new = shots.fresh and shots.list[1]
    if not new then return nil end
    return { gap = 9, pad = { 8, 0 }, new.picture and image(new.picture, { width = 32, height = 20, radius = 6 }) or icon("image", { size = 15 }),
      text("Screenshot", { weight = 600 }), row { width = 2 } }
  end,

  panel = {
    width = 348,
    view = function(opened)
      if opened then copied = nil end
      local cells = { columns = 2, gap = 10 }
      for _, s in ipairs(shots.list or {}) do cells[#cells + 1] = shot(s) end
      return { gap = 12,
        row { pad = { 4, 0 }, text("Screenshots", { size = 17, weight = 600, grow = 1 }),
          button("New", { icon = "camera", height = 32, on_click = function() action.toggle("snip") end }) },
        #cells > 0 and grid(cells) or row { height = 80, justify = "center", text(shots.list and "No screenshots yet" or "Looking", { size = 12, color = "faint" }) },
        #cells > 0 and row { justify = "center", text("Click to copy, drag to share, right-click to open", { size = 11, color = "faint" }) } or nil }
    end,
  },
}
