-- How windows are laid out. Your own values go into %APPDATA%/Tileshell/windows.lua; rules there come before the ones below.
return {
  tile = true, -- false: windows float until Super+Alt+L tiles a workspace
  follow_mouse = true, -- the window under the pointer has the keyboard

  gaps_in = 6,
  gaps_out = 12,
  border = 2,
  active = "accent", -- the border runs from this colour ...
  active_to = "violet", -- ... to this one
  inactive = "#22252f",

  desktop_icons = false, -- the dock and search replace them

  -- Programs that games are started with by shortcuts of their own, by file name: then these count as games.
  launchers = {},

  -- First match wins. `app` is the program's file name; `title` is any part of the window's title.
  rules = {
    { app = "calculatorapp", float = true },
    { app = "calculator", float = true },
    { app = "taskmgr", float = true },
    { app = "systemsettings", float = true, size = { 1200, 860 } },
    -- At first it is only a frame that Windows lends it, with its title.
    { app = "applicationframehost", title = "Settings", float = true, size = { 1200, 860 } },
    { title = "Picture-in-Picture", float = true, pin = true },
    { title = "Picture in picture", float = true, pin = true },
  },
}
