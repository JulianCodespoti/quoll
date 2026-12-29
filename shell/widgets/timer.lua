-- How long the next timer or reminder still takes. It is set in search: "timer 10 minutes", "remind me at 5pm to call mum".
local timers = source.timers()
local clock = source.clock { seconds = true }

return {
  on_click = function() action.search("stop timer") end,
  view = function()
    local next = timers.list and timers.list[1]
    if not next then return nil end
    local left = math.max(0, math.floor(next.due - clock.unix))
    local words = left >= 3600 and format("%d:%02d h", math.floor(left / 3600), math.floor(left / 60) % 60) or format("%d:%02d", math.floor(left / 60), left % 60)
    return { gap = 6, icon("timer", { size = 14, color = "accent" }), text(words, { size = 12, weight = 600, tabular = true }) }
  end,
}
