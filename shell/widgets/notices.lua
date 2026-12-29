-- Notifications. Right-click or Delete puts one away; the small arrow shows all of it and can mute its app. The
-- bell is on the bar while there are some you have not seen; Win+N opens the list at any time.
local notices, clock = source.notices(), source.clock()

local function age(at)
  local m = math.max(0, (clock.unix - at) // 60)
  if m < 1 then return "now" elseif m < 60 then return m .. " min" elseif m < 1440 then return m // 60 .. " h" end
  return m // 1440 .. " d"
end

local function small(name, act, tint)
  return row { width = 28, height = 28, radius = 14, justify = "center", hover = "hover", on_click = act, icon(name, { size = 15, color = tint or "dim" }) }
end

local function muted(app)
  for _, m in ipairs(notices.muted or {}) do if m == app then return true end end
end

-- How many of the newest are passed over, and how many are shown.
local first, room = 0, 8

local function turn(by)
  first = math.max(0, math.min(first + by, #(notices.list or {}) - room))
end

local function more(words, by)
  return row { id = words, justify = "center", pad = { 0, 6 }, radius = 12, hover = "hover", on_click = function() turn(by) end, text(words, { size = 12, color = "faint" }) }
end

-- The one that shows everything it says.
local whole

local function notice(n)
  local open = whole == n.id
  return row { id = "notice " .. n.id, align = "start", gap = 12, pad = { 12, 10 }, radius = 18, hover = "hover",
    on_click = function() action.notice("open", n.id) end, on_menu = function() action.notice("dismiss", n.id) end,
    on_delete = function() action.notice("dismiss", n.id) end,
    n.icon and image(n.icon, { size = 32, radius = 8 })
      or row { width = 32, height = 32, radius = 16, justify = "center", fill = "fill_strong", icon(n.ours and "sparkles" or "bell", { size = 15, color = n.ours and "accent" or "text" }) },
    column { gap = 2, grow = 1,
      row { text(n.title, { weight = 600, grow = 1, lines = open and 4 or nil }), text(age(n.at), { size = 11, color = "faint", tabular = true }) },
      n.body ~= "" and text(n.body, { size = 12, color = "dim", lines = open and 14 or 2 }) or nil,
      row { gap = 5, muted(n.app) and icon("bell-off", { size = 11, color = "faint" }) or nil, text(n.app, { size = 11, color = "faint" }) },
      open and not n.ours and row { id = "mute " .. n.id, height = 28, gap = 7, pad = { 10, 0 }, radius = 14, fill = "fill", hover = "hover", on_click = function() action.notice("mute", n.id) end,
        icon(muted(n.app) and "bell" or "bell-off", { size = 13, color = "dim" }), text(muted(n.app) and "Show this app again" or "Mute this app", { size = 12, color = "dim" }) } or nil },
    row { small(open and "chevron-up" or "chevron-down", function() whole = not open and n.id or nil end, "faint"),
      small("x", function() action.notice("dismiss", n.id) end, "faint") } }
end

return {
  view = function()
    if (notices.unseen or 0) == 0 then return nil end
    return { gap = 7, icon(notices.quiet and "bell-off" or "bell", { size = 15, color = "accent" }), text(notices.unseen, { weight = 600, tabular = true }) }
  end,

  panel = {
    width = 372,
    view = function(opened)
      if opened then
        first, whole = 0, nil
      end
      turn(0)
      local all = notices.list or {}
      local list = { gap = 2, pad = { 10, 14 }, on_scroll = function(up) turn(-up) end,
        row { pad = { 12, 4 }, gap = 4, text("Notifications", { size = 17, weight = 600, grow = 1 }),
          small(notices.quiet and "bell-off" or "bell", function() action.notice("quiet") end, notices.quiet and "accent" or nil),
          #all > 0 and small("trash", function() action.notice("clear") end) or nil } }
      if notices.quiet then list[#list + 1] = row { pad = { 12, 2 }, text("Quiet: they only come here", { size = 12, color = "faint" }) } end
      if first > 0 then list[#list + 1] = more(first .. " newer", -room) end
      for i = first + 1, math.min(first + room, #all) do list[#list + 1] = notice(all[i]) end
      local older = #all - first - room
      if older > 0 then list[#list + 1] = more(older .. " older", room) end
      if #all == 0 then list[#list + 1] = row { height = 72, justify = "center", text("Nothing new", { size = 12, color = "faint" }) } end
      return list
    end,
  },
}
