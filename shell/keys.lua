-- Every shortcut. Each line: the keys, what it does, and a window command or a function.
-- Your own go into %APPDATA%/Tileshell/keys.lua: a list like this of just what is new or different. The same keys take the place of the
-- line here, and a line with nothing but the keys, `{ "super+q" }`, frees them.
--
-- Super is the Alt key, where the thumb is, and "alt" below is then the Windows key. `super = "win"` puts both back. "win" by itself is a
-- tap on the Windows key.
-- While a game is in use, Alt belongs to it. Only Alt with a number, Tab or Escape still does what is said here.
local function open(app) return function() action.launch(app) end end
local function page(name) return function() action.open("ms-settings:" .. name) end end
local function show(widget) return function() action.toggle(widget) end end
local function press(keys) return function() action.keys(keys) end end

local keys = {
  super = "alt",
  -- Of the chords with the Windows key, these go to Windows: lock, the graphics driver anew, and the Game Bar with its recording.
  -- Any other that is not in the list below does nothing, for Windows would answer with something of its own.
  leave = { "alt+l", "alt+ctrl+shift+b", "alt+g", "super+alt+r", "super+alt+print" },

  -- Search and apps
  { "win", "Search", show "search" },
  { "super+space", "Search", show "search" },
  -- Win+S and Win+Q would open the search that comes with Windows.
  { "alt+s", "Search", show "search" },
  { "alt+q", "Search", show "search" },
  { "super+k", "All shortcuts", function() action.search("?") end },
  { "super+enter", "Terminal", open "Terminal" },
  { "super+ctrl+enter", "Terminal", open "Terminal" },
  { "super+shift+enter", "Browser", open "browser" },
  { "super+shift+b", "Browser", open "browser" },
  { "super+shift+f", "Files", function() action.open("explorer.exe") end },
  { "super+shift+q", "Calculator", open "Calculator" },
  { "super+shift+t", "Task Manager", function() action.open("taskmgr.exe") end },

  -- The window in use
  { "super+w", "Close window", "close" },
  { "super+q", "Close window", "close" },
  { "super+t", "Float or tile", "float" },
  { "super+f", "Full screen", "full" },
  { "super+alt+f", "Fill the workspace", "maximise" },
  { "super+o", "Pop out and keep on top", "pop" },
  { "super+m", "Minimise to the dock", "minimise" },
  { "super+j", "Turn the split", "split" },

  -- Layout
  { "super+alt+l", "Tiling on or off for this workspace", "layout" },
  { "super+shift+backspace", "Gaps on or off", "gaps" },
  { "super+shift+space", "Bar on or off", "bar" },

  -- Groups
  { "super+g", "Start or break up a group", "group" },
  { "super+alt+g", "Take window out of its group", "group out" },
  { "super+alt+tab", "Next window in group", "group next" },
  { "super+alt+shift+tab", "Previous window in group", "group previous" },
  { "super+ctrl+left", "Previous window in group", "group previous" },
  { "super+ctrl+right", "Next window in group", "group next" },
  { "super+alt+wheeldown", "Next window in group", "group next" },
  { "super+alt+wheelup", "Previous window in group", "group previous" },

  -- Workspaces
  { "super+tab", "Next workspace", "workspace next" },
  { "super+shift+tab", "Previous workspace", "workspace previous" },
  { "super+ctrl+tab", "Former workspace", "workspace former" },
  { "super+wheeldown", "Next workspace", "workspace next" },
  { "super+wheelup", "Previous workspace", "workspace previous" },
  { "super+s", "Scratchpad", "special scratch" },
  { "super+alt+s", "Move window to scratchpad", "move scratch" },
  { "super+grave", "Drop-down console", "special console" },
  { "super+shift+grave", "Move window to console", "move console" },

  -- Focus
  { "alt+tab", "Next window", "focus next" },
  { "alt+shift+tab", "Previous window", "focus previous" },
  { "ctrl+alt+tab", "Next monitor", "monitor next" },
  { "ctrl+alt+shift+tab", "Previous monitor", "monitor previous" },

  -- Mouse
  { "super+mouse1", "Move window", "grab move" },
  { "super+mouse2", "Resize window", "grab size" },

  -- System
  { "super+esc", "Control centre", show "quick" },
  { "super+ctrl+a", "Sound", function() action.toggle("quick", "sound") end },
  { "super+ctrl+b", "Bluetooth", function() action.toggle("quick", "bluetooth") end },
  { "super+ctrl+n", "Network", function() action.toggle("quick", "wifi") end },
  { "super+ctrl+p", "Power", function() action.toggle("quick", "power") end },
  { "super+ctrl+d", "Displays", show "displays" },
  { "super+ctrl+l", "Lock", function() action.lock() end },
  { "super+comma", "Notifications", show "notices" },
  { "super+ctrl+v", "Clipboard history", show "clipboard" },
  { "super+ctrl+e", "Emoji", show "emoji" },
  { "print", "Take a screenshot", show "snip" },
  { "super+print", "Take a screenshot", show "snip" },
  { "alt+shift+s", "Take a screenshot", show "snip" },
  { "super+e", "Overview of all windows", show "overview" },
  { "super+shift+s", "Latest screenshots", show "screenshots" },
  { "super+shift+a", "Coding agents", show "agents" },
  { "super+i", "Ask an agent", function() action.search("> ") end },
  { "super+shift+c", "Connections", show "connections" },

  -- The volume keys, with a level of our own instead of the one Windows would show
  { "volumeup", "Louder", function() action.step_volume(2); action.show_volume() end, held = true },
  { "volumedown", "Softer", function() action.step_volume(-2); action.show_volume() end, held = true },
  { "volumemute", "Mute", function() action.toggle_mute(); action.show_volume() end },

  -- What the Windows key would open in Windows, in our own way. (`alt` is the Windows key here.)
  { "alt+v", "Clipboard history", show "clipboard" },
  { "alt+period", "Emoji", show "emoji" },
  { "alt+n", "Notifications", show "notices" },
  { "alt+comma", "Notifications", show "notices" },
  { "alt+k", "Bluetooth", page "bluetooth" },
  { "alt+print", "Take a screenshot", show "snip" },
  { "alt+a", "Control centre", show "quick" },
  { "alt+e", "Files", function() action.open("explorer.exe") end },
  { "alt+r", "Search", show "search" },
  { "alt+d", "Overview of all windows", show "overview" },
  { "alt+p", "Displays", show "displays" },
  { "alt+i", "Windows' settings", page "" },
  { "alt+x", "Power", function() action.toggle("quick", "power") end },
  { "alt+w", "Agents", show "agents" },
  { "alt+m", "Minimise to the dock", "minimise" },
  { "alt+ctrl+left", "Previous workspace", "workspace previous" },
  { "alt+ctrl+right", "Next workspace", "workspace next" },
  -- Windows' own desktops would hide windows from us.
  { "alt+ctrl+d", "Next workspace", "workspace next" },

  -- Copy and paste that also works in terminals
  { "super+c", "Copy", press "ctrl+insert" },
  { "super+v", "Paste", press "shift+insert" },
  { "super+x", "Cut", press "ctrl+x" },
  { "super+a", "Select all", press "ctrl+a" },
}

local function add(chord, title, command) keys[#keys + 1] = { chord, title, command } end

for _, side in ipairs { "left", "right", "up", "down" } do
  add("super+" .. side, "Focus " .. side, "focus " .. side)
  -- Windows would snap the window to that side.
  add("alt+" .. side, "Swap window " .. side, "swap " .. side)
  add("super+shift+" .. side, "Swap window " .. side, "swap " .. side)
  add("super+alt+" .. side, "Join group " .. side, "group " .. side)
  add("super+shift+alt+" .. side, "Move workspace to monitor " .. side, "workspace " .. side)
  add("super+shift+ctrl+" .. side, "Move window to monitor " .. side, "move " .. side)
end

for n = 1, 10 do
  local key = n % 10
  add("super+" .. key, "Workspace " .. n, "workspace " .. n)
  add("alt+" .. key, "Workspace " .. n, "workspace " .. n)
  add("super+shift+" .. key, "Move window to workspace " .. n, "move " .. n)
  add("super+shift+alt+" .. key, "Send window to workspace " .. n, "move " .. n .. " silent")
  if n <= 5 then add("super+alt+" .. key, "Window " .. n .. " of the group", "group " .. n) end
end

-- Minus and equal size the window: across, or down with Shift. Alt makes the steps small, Ctrl large.
for extra, by in pairs { [""] = 100, ["alt+"] = 25, ["ctrl+"] = 300 } do
  add("super+" .. extra .. "minus", "Move the split left by " .. by, "resize -" .. by .. " 0")
  add("super+" .. extra .. "equal", "Move the split right by " .. by, "resize " .. by .. " 0")
  add("super+shift+" .. extra .. "minus", "Move the split up by " .. by, "resize 0 -" .. by)
  add("super+shift+" .. extra .. "equal", "Move the split down by " .. by, "resize 0 " .. by)
end

return keys
