-- A notification that just came in, in the corner below the bar. Click to go to the app, right-click to put it
-- away. While the pointer rests on it, it stays.
local function sender(n)
  if n.icon then return image(n.icon, { size = 36, radius = 9 }) end
  return row { width = 36, height = 36, radius = 18, justify = "center", fill = "fill_strong", icon(n.ours and "sparkles" or "bell", { size = 17, color = n.ours and "accent" or "text" }) }
end

return {
  width = 348,
  time = 6, -- seconds

  view = function(list)
    local out = { gap = 2, pad = { 8, 8 } }
    for _, n in ipairs(list) do
      out[#out + 1] = row { id = "notice " .. n.id, gap = 12, pad = { 10, 9 }, radius = 18, hover = "hover",
        on_click = function() action.notice("open", n.id) end, on_menu = function() action.notice("dismiss", n.id) end,
        sender(n),
        column { gap = 2, grow = 1,
          text(n.title, { weight = 600 }),
          n.body ~= "" and text(n.body, { size = 12, color = "dim", lines = 3 }) or nil,
          not n.ours and n.app ~= n.title and text(n.app, { size = 11, color = "faint" }) or nil } }
    end
    return out
  end,
}
