-- Every colour and size in the shell. Colours are #rrggbb or #rrggbbaa. Your own values go into %APPDATA%/Tileshell/theme.lua.
return {
  -- One accent, used sparingly.
  accent = "#8ea2ff",
  violet = "#c3a2ff",
  good = "#8fdcaa",
  warn = "#eec27a",
  bad = "#f47b8b",

  text = "#f5f6f9",
  dim = "#f5f6f9a6",
  faint = "#f5f6f970",
  ink = "#0e1016", -- text on a light or accent fill

  -- Glass: the tint, and how much wallpaper light comes through (0 to 1).
  glass = "#151821",
  glass_light = 0.34,
  panel = "#14161e",
  panel_light = 0.26,
  dock_light = 0.42,

  -- Surfaces on glass.
  fill = "#ffffff12",
  fill_strong = "#ffffff1f",
  hover = "#ffffff14",
  selected = "#ffffff1c",
  edge = "#ffffff17",

  -- Animation duration: 0 for still, 1 for normal.
  motion = 1,

  font = "Inter",
  font_scale = 1,
  blur = 0, -- extra softening of the frosted wallpaper map
  bar_position = "top",
  bar_radius = 32,
  bar_height = 34,
  bar_margin = 8,
  gap = 8,
  panel_radius = 26,
}
