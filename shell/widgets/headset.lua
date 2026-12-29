-- A warning when the headset is about to run out. Its charge is always in the sound page of `quick`.
local headset = source.headset()
local LOW = 20

return {
  on_click = function() action.toggle("quick", "sound") end,
  view = function()
    if not headset.on or headset.charging or headset.level > LOW then return nil end
    return { gap = 7, icon("headphones", { size = 15, color = "bad" }), text("Headset " .. headset.level .. "%", { weight = 600, tabular = true }) }
  end,
}
