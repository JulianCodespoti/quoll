-- Date and time. Click for the month.
local clock = source.clock()
local offset = 0 -- months away from this one

local function month_grid(year, month, today)
  local lengths = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 }
  if year % 4 == 0 and (year % 100 ~= 0 or year % 400 == 0) then lengths[2] = 29 end
  -- Zeller's congruence, shifted so that Monday is 0.
  local m, y = month, year
  if m < 3 then m, y = m + 12, y - 1 end
  local first = (1 + (13 * (m + 1)) // 5 + y + y // 4 - y // 100 + y // 400 + 5) % 7

  local cells = { columns = 7, gap = 2 }
  for _, d in ipairs { "M", "T", "W", "T", "F", "S", "S" } do
    cells[#cells + 1] = row { height = 26, justify = "center", text(d, { size = 11, weight = 600, color = "faint" }) }
  end
  for _ = 1, first do cells[#cells + 1] = row { height = 34 } end
  for d = 1, lengths[month] do
    local now = d == today
    cells[#cells + 1] = row { height = 34, justify = "center",
      row { width = 32, height = 32, radius = 16, justify = "center", fill = now and "accent" or nil,
        text(d, { weight = now and 700 or 500, color = now and "ink" or "text" }) } }
  end
  return grid(cells)
end

return {
  view = function()
    return {
      gap = 9,
      text(format("%s %d %s", clock.day_name:sub(1, 3), clock.day, clock.month_name:sub(1, 3)), { color = "dim" }),
      text(clock.time, { weight = 600, tabular = true }),
    }
  end,

  panel = {
    width = 296,
    view = function(opened)
      if opened then offset = 0 end
      local index = clock.year * 12 + clock.month - 1 + offset
      local year, month = index // 12, index % 12 + 1
      local names = { "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December" }
      local function turn(name, by)
        return row { width = 30, height = 30, radius = 15, justify = "center", hover = "hover",
          on_click = function() offset = by == 0 and 0 or offset + by end, icon(name, { size = 16, color = "dim" }) }
      end
      return {
        gap = 10, depth = index, -- later months come from the right
        row { gap = 2, pad = { 4, 0 },
          row { gap = 7, grow = 1, on_click = function() offset = 0 end,
            text(names[month], { size = 17, weight = 600 }), text(year, { size = 17, color = "faint" }) },
          turn("chevron-left", -1), turn("chevron-right", 1) },
        month_grid(year, month, offset == 0 and clock.day or nil),
      }
    end,
  },
}
