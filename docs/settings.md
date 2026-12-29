# Your settings

Yours live in `%APPDATA%\Tileshell`, apart from the ones Tileshell ships in `shell/`. An update never touches them. Search for
**Tileshell: my settings** to open the folder; it may be empty.

A file there has the same name as a shipped one and holds **only what is different**. Save it and the running shell takes it over at
once. A file with a mistake is not taken over: the version before stays, and `%LOCALAPPDATA%\Tileshell\log.txt` names the file and
the line. `tileshell config` prints everything that is in force.

| File | What yours does to the shipped one |
|---|---|
| `appearance.ini` | Final visual overrides, shared by the Appearance panel and agents (see below) |
| `theme.lua` | Each colour or size replaces the one of that name |
| `layout.lua` | Each list (`left`, `center`, `right`, `game`, and those in `other`) replaces the shipped list; `"..."` in it stands for everything that was there |
| `windows.lua` | Each value replaces its namesake. Your `rules` come before the shipped ones, and the first that fits counts |
| `dock.lua`, `banner.lua` | Each value replaces its namesake |
| `keys.lua` | Your shortcuts are added; the same keys replace the shipped line; a line with only the keys frees them |
| `commands.lua` | Your commands are added; the same title replaces the shipped one; `run = false` removes it. Your other words for an app (`app = true`) replace the shipped ones for it |
| `widgets/<name>.lua` | Yours is used instead of the shipped widget, or is a new one |
| `assets/` | Wallpapers, by name in `action.wallpaper("mine.jpg")` |

## Appearance

Search **Appearance** or click the palette in Control Centre. Choose **Orbit**, **Pearl**, **Ember**, **Carbon**, **Lagoon** or **Iris** in
one click. A card replaces the visual overrides, not your widget lists, shortcuts or window rules. **Bar** sets size, position and corners;
**Style** sets type, colour and glass; **Windows** has gaps, borders and motion. In **Widgets**, choose Main or Other displays, choose a
side or Hide, and use the arrows to reorder each side. Widgets without anything to say still hide. Search works even with an empty bar.
Tab and Shift+Tab move between controls, Enter activates one, and arrows adjust a slider. Changes show as you drag and save on release.
**Done** closes the panel. **Revert** restores what you opened (or the most recent external edit); **Reset** removes all appearance overrides.

Or save `%APPDATA%\Tileshell\appearance.ini` directly. No build, command or restart. It is plain UTF-8: one `name = value` per line,
no quotes or sections, `#` or `;` at the start of a comment line. Use a temporary file and rename over it for a single update.
`tileshell config` shows your overrides and the resulting layout. A bad live edit leaves the last working appearance in place.

```ini
preset = Lagoon
bar_position = top
bar_height = 36
bar_margin = 6
gap = 5
accent = #90ffd9
font = Segoe UI
font_scale = 1.05
blur = 8
motion = 0.7
left = workspaces, clock
center =
right = quick, ...
```

The order is shipped Lua → your Lua → preset → individual lines (regardless of line order). A preset changes only the values it
specifies in [looks.lua](../shell/looks.lua). Remove a line to inherit it; remove the file to go back to your Lua. The panel never
rewrites Lua. Prefer one place for any particular setting. Most sizes are logical pixels. Names are case-sensitive except preset names.

| Key | Values |
|---|---|
| `bar_position`, `bar_height` | `top` or `bottom`; 26–64. A bottom bar lifts the dock, not its hot edge |
| `bar_margin`, `gap`, `bar_radius`, `panel_radius` | 0–32, 0–32, 0–32 and 0–40 respectively; corner radii stop at half the height |
| `left`, `center`, `right` | Comma-separated names from `widgets/` in order; empty hides the side. `...` inserts that side's inherited names not listed yet. Use a name once per bar |
| `other_left`, `other_center`, `other_right`, `game` | Same for secondary monitors; `game` is a list of names to keep when gaming |
| `gaps_in`, `gaps_out`, `border` | 0–40 per window side, 0–64 around the work area, 0–10 for the focus border |
| `active`, `active_to`, `inactive` | Border colours, hex or `accent` / `violet` |
| `font`, `font_scale` | `Inter` (bundled) or an installed Windows font family; 0.8–1.25. Windows substitutes for missing fonts |
| `accent`, `violet`, `text`, `dim`, `faint`, `ink`, `good`, `warn`, `bad` | `#rrggbb` or `#rrggbbaa`; keep text legible against both glass and fills. `ink` is for text on the accent |
| `glass`, `panel`, `fill`, `fill_strong`, `hover`, `selected`, `edge` | Surface colours. Glass tints use RGB; use the light settings to mix in wallpaper |
| `glass_light`, `panel_light`, `dock_light` | 0–1: wallpaper contribution to the bar, panels and dock. Set to 0 for solid tints |
| `blur` | 0–24 extra blur radius in cells of the already frosted wallpaper map. Not a live capture of windows behind the panel |
| `motion` | Duration multiplier 0–2; 0 off, 1 normal |

Sizes and blur in this file are whole numbers; scales, light and motion can have decimals. To try the editor without saving anything:
`./tileshell.exe widget appearance --press Pearl --press Style` or `./tileshell.exe preview --view appearance`.
For a screenshot match, use [this prompt](../prompts/appearance.md).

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
