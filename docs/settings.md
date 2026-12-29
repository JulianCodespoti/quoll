# Your settings

Yours live in `%APPDATA%\Tileshell`, apart from the ones Tileshell ships in `shell/`. An update never touches them. Search for
**Tileshell: my settings** to open the folder; it may be empty.

A file there has the same name as a shipped one and holds **only what is different**. Save it and the running shell takes it over at
once. A file with a mistake is not taken over: the version before stays, and `%LOCALAPPDATA%\Tileshell\log.txt` names the file and
the line. `tileshell config` prints everything that is in force.

| File | What yours does to the shipped one |
|---|---|
| `theme.lua` | Each colour or size replaces the one of that name |
| `layout.lua` | Each list (`left`, `center`, `right`, `game`, and those in `other`) replaces the shipped list; `"..."` in it stands for everything that was there |
| `windows.lua` | Each value replaces its namesake. Your `rules` come before the shipped ones, and the first that fits counts |
| `dock.lua`, `banner.lua` | Each value replaces its namesake |
| `keys.lua` | Your shortcuts are added; the same keys replace the shipped line; a line with only the keys frees them |
| `commands.lua` | Your commands are added; the same title replaces the shipped one; `run = false` removes it. Your other words for an app (`app = true`) replace the shipped ones for it |
| `widgets/<name>.lua` | Yours is used instead of the shipped widget, or is a new one |
| `assets/` | Wallpapers, by name in `action.wallpaper("mine.jpg")` |

## Examples

Another accent, and calmer corners:

```lua
-- %APPDATA%/Tileshell/theme.lua
return { accent = "#7ee0c0", panel_radius = 18 }
```

The focused window, Alt+Tab selection and workspace overview share the accent. For a gradient, set
`active = "accent", active_to = "violet"` in `windows.lua`. Both accept theme colour names or hex colours.

Your terminal, a key given back to the programs, and one of your own:

```lua
-- %APPDATA%/Tileshell/keys.lua
return {
  { "super+enter", "Terminal", function() action.launch("Alacritty") end },
  { "super+w" },
  { "super+shift+m", "Mail", function() action.open("https://mail.proton.me") end },
}
```

`super` is the Alt key, where the thumb is; `alt` in this file then means the Windows key. `super = "win"` in the same table swaps
them back. `tileshell config` lists every shortcut.

Things search should know:

```lua
-- %APPDATA%/Tileshell/commands.lua
return {
  { title = "Projects", detail = "Folders", icon = "code", keywords = "repos code", run = function() action.open("D:/projects") end },
  { title = "Ask an agent", takes = true, icon = "sparkles", run = function(words) action.ask_agent(words, "D:/projects", "claude") end },
  { title = "Back up", icon = "save", run = function() action.task("Backup", "& '" .. home .. "/tools/backup.ps1'", "Copying") end },
}
```

A program that should float, and one that belongs on workspace 4:

```lua
-- %APPDATA%/Tileshell/windows.lua
return {
  gaps_out = 8,
  rules = {
    { app = "keepassxc", float = true, size = { 1000, 700 } },
    { app = "slack", workspace = 4 },
  },
}
```

A widget of your own is described in [widgets.md](widgets.md), and [`prompts/make-it-mine.md`](../prompts/make-it-mine.md) has an
agent do all of this by asking you a few questions.

Your widget first on the right, and one shipped list without the system load:

```lua
-- %APPDATA%/Tileshell/layout.lua
return {
  right = { "disk", "..." },
  other = { right = { "notices", "quick" } },
}
```

## Where else Tileshell keeps things

`%LOCALAPPDATA%\Tileshell` is a cache: the app list, the file index, icons, blurred wallpapers, the log. It is made again when deleted;
only timers, the dock's order, saved arrangements of monitors and what search has learnt from you are lost with it.
