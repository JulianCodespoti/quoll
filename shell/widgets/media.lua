-- What is playing. Click to pause and to go on; hidden while nothing plays.
local media = source.media()
local paused -- the title that was paused here, which stays so that it can go on

return {
  on_click = function()
    paused = media.playing and media.title or nil
    action.media("toggle")
  end,
  on_scroll = function(up) action.media(up > 0 and "previous" or "next") end,
  view = function()
    if media.playing then paused = nil end
    if not media.playing and not (media.available and paused == media.title) then return nil end
    return {
      icon(media.playing and "audio-lines" or "play", { size = 15, color = media.playing and "violet" or "dim" }),
      row { width = 150, text(media.title, { color = media.playing and "text" or "dim" }) },
    }
  end,
}
