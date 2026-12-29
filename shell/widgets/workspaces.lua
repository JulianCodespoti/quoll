-- This monitor's workspaces with the apps on them. Click an app to go to it, a number to go there.
local spaces = source.workspaces()

local function app(w, active)
  return row { id = "window " .. w.id, width = 26, height = 26, radius = 9, justify = "center", hover = "hover",
    fill = w.focused and "fill_strong" or nil, glide = w.focused and "focused" or nil,
    carry = true, on_click = function() wm("window " .. w.id .. " focus") end,
    on_menu = function() action.window_menu(w.id) end,
    image(w.icon, { size = 18, radius = 0, faded = w.small }) }
end

return {
  on_scroll = function(up) wm(up > 0 and "workspace previous" or "workspace next") end,
  view = function(screen)
    local list = { gap = 4, pad = { 4, 0 },
      row { width = 28, height = 26, radius = 13, justify = "center", hover = "hover",
        on_click = function() action.toggle("search") end, icon("search", { size = 15, color = "dim" }) } }
    for _, s in ipairs(spaces.list or {}) do
      if s.screen == screen then
        local inside = { id = "space " .. s.index .. (s.name or ""), glide = s.active and "active" or nil, gap = 1, pad = { #s.windows > 0 and 3 or 0, 0 }, height = 26, radius = 13,
          fill = s.active and "fill" or nil, hover = #s.windows == 0 and "hover" or nil,
          row { width = 22, height = 26, justify = "center", carry = true, on_click = function()
              if s.index > 0 then wm("workspace " .. s.index) else wm("special " .. s.name) end
            end,
            s.index > 0 and text(s.index, { size = 12, weight = 600, tabular = true, color = s.active and "text" or "faint" })
              or icon(s.name == "console" and "terminal" or "layers", { size = 13, color = "violet" }) } }
        -- Six fit. Of more, the one in use is always among them, and a number says how many are left.
        local most, last = 6, nil
        for i, w in ipairs(s.windows) do
          if w.focused and i > most then last = w end
        end
        for i, w in ipairs(s.windows) do
          if i < most or i == most and not last then inside[#inside + 1] = app(w, s.active) end
        end
        if last then inside[#inside + 1] = app(last, s.active) end
        if #s.windows > most then
          inside[#inside + 1] = row { height = 26, pad = { 5, 0 }, text("+" .. #s.windows - most, { size = 11, weight = 600, color = "dim" }) }
        end
        list[#list + 1] = row(inside)
      end
    end
    return list
  end,
}
