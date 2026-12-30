-- Programs that run in the background. Click one to open it, right-click for all that can be done with it.
local tray = source.tray()
local chosen -- the one whose actions are shown
local sure -- whether "Force quit" waits for a second click: what is not saved is lost

local function act(name, icon_name, run, tint)
  return row { gap = 11, pad = { 10, 7 }, radius = 12, hover = "hover", on_click = run,
    row { width = 20, justify = "center", icon(icon_name, { size = 14, color = tint or "dim" }) }, text(name, { size = 12, grow = 1, color = tint }) }
end

local function actions(i)
  local function ends(how)
    return function()
      action.tray(i.id, how)
      chosen, sure = nil, nil
    end
  end
  return column { gap = 0, pad = { 0, 4 }, act("Open", "external-link", function() action.tray(i.id) end),
    act("Its own menu", "menu", function() action.tray(i.id, "menu") end),
    act("Restart", "rotate-ccw", ends "restart"),
    -- One that runs as administrator would not hear it. Its own menu has a way out.
    not i.admin and act("Quit", "power", ends "quit") or nil,
    act(sure and "Click again to force quit" or "Force quit", "circle-x", sure and ends "force" or function() sure = true end, "bad"),
    i.admin and row { pad = { 10, 6 }, text("Runs as administrator, so Windows asks first", { size = 11, color = "dim" }) } or nil }
end

return {
  view = function()
    if (tray.count or 0) == 0 then return nil end
    return { gap = 6, icon("inbox", { size = 15 }), text(tray.count, { size = 12, color = "dim", tabular = true }) }
  end,

  panel = {
    width = 300,
    view = function(opened)
      if opened then chosen, sure = nil, nil end
      local list = { gap = 2, pad = { 8, 10 }, row { pad = { 10, 4 }, text("In the background", { size = 14, weight = 600 }) } }
      for _, i in ipairs(tray.list or {}) do
        local open = chosen == i.id
        local line = row { id = i.id, gap = 11, pad = { 10, 7 }, radius = 12, hover = "hover",
          on_click = function() action.tray(i.id) end,
          on_menu = function()
            -- Windows' own icons only have their menu.
            if not i.quits then return action.tray(i.id, "menu") end
            chosen, sure = not open and i.id or nil, nil
          end,
          image(i.icon, { size = 20, radius = 0 }), text(i.name, { grow = 1, lines = 2, weight = open and 600 or 500 }) }
        list[#list + 1] = open and column { gap = 0, radius = 14, fill = "fill", line, actions(i) } or line
      end
      list[#list + 1] = row { pad = { 10, 6 }, text("Right-click to restart or force quit", { size = 11, color = "faint" }) }
      return list
    end,
  },
}
