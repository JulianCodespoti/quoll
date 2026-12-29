-- The dock. Icons can be dragged into another order; right-click one to keep it here or remove it.
local function item(name, icon_name, act, tint)
  return row { gap = 10, pad = { 10, 8 }, radius = 12, hover = "hover", on_click = act,
    icon(icon_name, { size = 15, color = tint or "dim" }), text(name, { grow = 1, color = tint }) }
end

return {
  size = 48,
  zoom = 72, -- how large an icon grows under the pointer; the same as size turns that off

  -- "empty": out while a workspace has no windows, otherwise when the pointer touches the bottom edge.
  -- "always", "hidden" (only for the pointer) and "never" are the others.
  show = "empty",

  -- What a new dock starts with. After that, the dock remembers its own order.
  pinned = { "File Explorer", "Microsoft Edge", "Terminal", "Settings" },

  menu = {
    width = 270,
    view = function(app)
      local list = { gap = 2, pad = { 8, 8 },
        row { pad = { 10, 6 }, text(app.name, { size = 14, weight = 600 }) } }
      for _, w in ipairs(app.windows) do
        list[#list + 1] = row { id = "window " .. w.id, gap = 10, pad = { 10, 8 }, radius = 12, hover = "hover",
          on_click = function() wm("window " .. w.id .. " focus") end,
          row { width = 6, height = 6, radius = 3, fill = w.focused and "accent" or w.small and "faint" or "dim" },
          text(w.title ~= "" and w.title or app.name, { grow = 1 }),
          row { width = 24, height = 24, radius = 12, justify = "center", hover = "fill_strong",
            on_click = function() wm("window " .. w.id .. " close") end, icon("x", { size = 13, color = "dim" }) } }
      end
      if #app.windows > 0 then list[#list + 1] = row { pad = { 10, 4 }, divider { grow = 1 } } end
      list[#list + 1] = item("New window", "plus", function() action.app("new", app.key) end)
      list[#list + 1] = app.pinned and item("Remove from dock", "pin-off", function() action.app("unpin", app.key) end)
        or item("Keep in dock", "pin", function() action.app("pin", app.key) end)
      if #app.windows > 0 then
        list[#list + 1] = item(#app.windows > 1 and "Close all" or "Quit", "power", function() action.app("quit", app.key) end, "bad")
      end
      return list
    end,
  },
}
