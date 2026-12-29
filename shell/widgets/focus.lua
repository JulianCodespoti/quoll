-- A focus timer. Not on the bar by default: add "focus" to layout.lua to use it.
local clock = source.clock { seconds = true }

local choices = { 15, 25, 50 }
local choice = 25
local state = "idle" -- idle, running, paused, done
local total = 0
local end_at = nil
local remaining = 0

local function sync(t)
  if state ~= "running" or not t then return end
  if not end_at then end_at = t + remaining end
  local left = end_at - t
  if left <= 0 then
    remaining = 0
    state = "done"
  else
    remaining = left
  end
end

local function time_left()
  if state == "idle" then return choice * 60 end
  return math.max(0, remaining)
end

local function percent()
  if state == "idle" or total <= 0 then return 0 end
  return math.max(0, math.min(1, 1 - remaining / total)) * 100
end

local function time_text()
  local left = math.floor(time_left())
  return format("%02d:%02d", math.floor(left / 60), left % 60)
end

local function primary_label()
  if state == "running" then return "Pause" end
  if state == "paused" then return "Resume" end
  return "Start"
end

local function primary_icon()
  if state == "running" then return "pause" end
  return "play"
end

local function status_text()
  if state == "running" then return "Focusing" end
  if state == "paused" then return "Paused" end
  if state == "done" then return "Session complete" end
  return choice .. " minute session"
end

local function primary_click()
  local t = clock.unix
  if state == "idle" then
    total = choice * 60
    remaining = total
    end_at = t and (t + total) or nil
    state = "running"
  elseif state == "running" then
    if t and end_at then
      local left = end_at - t
      if left <= 0 then
        remaining = 0
        state = "done"
      else
        remaining = left
        state = "paused"
      end
    else
      state = "paused"
    end
  elseif state == "paused" then
    if remaining <= 0 then
      state = "done"
    else
      end_at = t and (t + remaining) or nil
      state = "running"
    end
  else
    total = choice * 60
    remaining = total
    end_at = t and (t + total) or nil
    state = "running"
  end
end

local function reset_click()
  state = "idle"
  total = 0
  remaining = 0
  end_at = nil
end

return {
  view = function()
    if state == "running" then sync(clock.unix) end
    if state == "idle" then
      return { icon("timer", { size = 16 }) }
    end
    local color = "accent"
    if state == "paused" then color = "dim" elseif state == "done" then color = "good" end
    local label = state == "done" and "Done" or time_text()
    return {
      ring(percent(), { size = 14, color = color }),
      text(label, { tabular = true, color = state == "paused" and "dim" or nil }),
    }
  end,

  panel = {
    width = 300,
    view = function()
      if state == "running" then sync(clock.unix) end
      local active = state ~= "idle"
      local color = "accent"
      if state == "paused" then color = "dim" elseif state == "done" then color = "good" end
      return {
        gap = 12,
        row {
          align = "center",
          text("Focus", { size = 17, weight = 600 }),
          spacer(),
          active and button("Reset", { on_click = reset_click, icon = "rotate-ccw" }) or nil,
        },
        column {
          gap = 10,
          align = "center",
          fill = "fill",
          radius = 20,
          pad = { 18, 18 },
          ring(percent(), { size = 168, color = color,
            text(time_text(), { size = 40, weight = 600, tabular = true }),
            text(status_text(), { size = 13, color = state == "done" and "good" or "dim" }) }),
        },
        not active and row {
          gap = 8,
          button("15 min", {
            grow = 1,
            on = choice == 15, glide = choice == 15 and "choice" or nil,
            on_click = function() choice = 15 end,
          }),
          button("25 min", {
            grow = 1,
            on = choice == 25, glide = choice == 25 and "choice" or nil,
            on_click = function() choice = 25 end,
          }),
          button("50 min", {
            grow = 1,
            on = choice == 50, glide = choice == 50 and "choice" or nil,
            on_click = function() choice = 50 end,
          }),
        } or nil,
        button(primary_label(), {
          primary = true,
          icon = primary_icon(),
          grow = 1,
          on_click = primary_click,
        }),
      }
    end,
  },
}
