-- Shows that the microphone is muted, so that nobody talks to no one. A click turns it on again.
local audio = source.audio()

return {
  on_click = function() action.toggle_mic() end,
  view = function()
    if not audio.mic_muted then return nil end
    return icon("mic-off", { size = 15, color = "bad" })
  end,
}
