-- Programs that run in the background. Click an icon to open it, right-click for its menu.
local tray = source.tray()

return {
  view = function()
    if (tray.count or 0) == 0 then return nil end
    return { gap = 6, icon("inbox", { size = 15 }), text(tray.count, { size = 12, color = "dim", tabular = true }) }
  end,

  panel = {
    width = 300,
    view = function()
      local list = { gap = 2, pad = { 8, 10 }, row { pad = { 10, 4 }, text("In the background", { size = 14, weight = 600 }) } }
      for _, i in ipairs(tray.list or {}) do
        list[#list + 1] = row { id = i.id, gap = 11, pad = { 10, 7 }, radius = 12, hover = "hover",
          on_click = function() action.tray(i.id) end,
          on_menu = function() action.tray(i.id, "menu") end,
          image(i.icon, { size = 20, radius = 0 }), text(i.name, { grow = 1 }) }
      end
      list[#list + 1] = row { pad = { 10, 6 }, text("Right-click for a program's menu", { size = 11, color = "faint" }) }
      return list
    end,
  },
}
