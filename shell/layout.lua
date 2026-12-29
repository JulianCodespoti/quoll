-- What is on the bars, in order. Each name is a file in widgets/, here or in %APPDATA%/Tileshell/widgets.
-- Your own lists go into %APPDATA%/Tileshell/layout.lua; a list there takes the place of the one here.
return {
  left = { "workspaces" },
  center = { "clock" },
  right = { "notices", "timer", "agents", "screenshots", "media", "game", "connections", "mic", "headset", "stats", "displays", "tray", "quick" },

  -- The bars on the other monitors.
  other = {
    left = { "workspaces" },
    center = { "clock" },
    right = { "notices", "timer", "agents", "screenshots", "game", "connections", "mic", "headset", "displays", "quick" },
  },

  -- All that stays while a game is in front. `headset` shows only when it is about to run out.
  game = { "clock", "game", "headset" },
}
