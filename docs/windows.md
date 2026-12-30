# Windows and workspaces

Every monitor has its own workspaces 1 to 10. Windows tile in a spiral, as in Hyprland, and focus follows the mouse. The shortcuts are
in [`shell/keys.lua`](../shell/keys.lua), and **Super+K** shows them all. Super is the Alt key unless you change that.

With `follow_mouse = true`, moving the pointer over a window gives it the keyboard without raising it. Search, new
app launches and workspace shortcuts use the monitor under the pointer, even between windows. A keyboard switch
keeps focus until you move the pointer. Full-screen games keep control of their mouse.

| Keys | Do |
|---|---|
| Super+Tab, Windows+Tab | Next workspace; next window |
| Super+1…0, Super+Shift+1…0 | Go to a workspace; take the window there |
| Super+arrows, Super+Shift+arrows | Focus a neighbour; swap with it |
| Super+drag, Super+right drag | Move a window; size it |
| Super+T, Super+F, Super+O | Float; full screen; pop out above everything |
| Super+G, Super+Alt+Tab | Group windows behind tabs; go through them |
| Super+S, Super+` | Scratchpad; drop-down console |
| Super+E | Everything at a glance |
| Super+W | Close |

## Switch by last use

To use Alt+Tab for recent windows instead of workspaces, put these two lines inside the table in your
`%APPDATA%\Tileshell\keys.lua` (or use the whole example for a new file):

```lua
return {
  { "super+tab", "Recent windows", "switch next" },
  { "super+shift+tab", "Recent windows in reverse", "switch previous" },
}
```

Tap Alt+Tab to go back to the last window. Hold Alt to see the list. Tab and Shift+Tab, or the arrow keys, go through it
without moving windows. Release Alt to choose or press Escape to cancel. The list keeps its order until you let go.
Every window has a live preview, on other workspaces too. Games and minimised windows show their icon instead.

The window comes into view on its own monitor and workspace, even if minimised or behind a group tab. The pointer stays put.
An ordinary floating window can go behind the tile you choose. Pop it out with Super+O if it should stay above the tiles.

The list stays on the monitor under the pointer when you first press Tab. With `follow_mouse = false` it uses the
monitor with keyboard focus instead. Opening the list does not change focus.
Games never get live previews. With `super = "win"`, use `alt` instead of `super` in both lines for physical Alt+Tab.
To leave it to Windows everywhere, replace the two entries with `{ "super+tab" }` and
`{ "super+shift+tab" }` (again, `alt` if you swapped the keys).

## Commands

These work as `wm(command)` in Lua, as the third part of a line in `keys.lua`, and as `tileshell send wm <command>`. They act on the window
in focus.

| Command | Does |
|---|---|
| `focus left` (`right`, `up`, `down`, `next`, `previous`) | Focus another window, or the next monitor when there is none |
| `switch next`, `switch previous` | Step through recent windows across monitors and workspaces; on Alt+Tab or Win+Tab, hold the modifier to choose |
| `swap left`, `move left` | Swap with the neighbour; send to the monitor on that side |
| `workspace 3` (`next`, `previous`, `former`) | Go there |
| `workspace left` | Move the whole workspace to the monitor on that side |
| `move 3`, `move 3 silent` | Take the window to a workspace, or send it without following |
| `special scratch`, `move scratch` | Show or hide the scratchpad; put the window on it. `console` is a second one |
| `float`, `pop`, `full`, `maximise`, `minimise`, `close` | `pop` floats above everything |
| `split`, `resize 100 0`, `gaps`, `layout` | Turn the split; move it; gaps on or off; tiling on or off for this workspace |
| `group` (`left` …, `out`, `next`, `previous`, `2`) | Windows behind tabs |
| `monitor next` (`previous`) | Focus another monitor |
| `window <id> focus` (`close`) | Focus or close the window with that number; `tileshell state` lists them |
| `grab move`, `grab size` | For mouse buttons in `keys.lua`: take the window under the pointer |
| `bar` | Show or hide the bars |

## Rules for single programs

A rule in `windows.lua` has `app` (the file name without `.exe`) or `title` (any part of it), and any of `float`, `pin` (popped out from
the start), `ignore`, `workspace` and `size`. The first that fits counts.

## As administrator

Search for **Tileshell: run as administrator**, or type `tileshell admin on`: now and at every logon the shell runs as administrator. Windows asks for permission once. From then on every window
tiles, moves and closes like any other. **Tileshell: run without administrator** or `tileshell admin off` goes back.

- A copy of the shell lies in `C:\Program Files\Tileshell`, where other programs cannot change it, and a task called Tileshell starts it. After an
  update or a change to `shell/`, `tileshell admin on` brings the copy up to date; `install.ps1` does so by itself. Your own settings work as before.
- What the shell opens has ordinary rights, as if you had opened it in Explorer. Before anything is switched on, this is tried out.
- What it means for safety is in [SECURITY.md](../SECURITY.md).

## What cannot be done

- Windows of programs that run as administrator cannot be moved, and shortcuts do not reach the shell while one has the focus,
  unless the shell runs [as administrator](#as-administrator) itself.
- Ctrl+Alt+Del, the lock screen and the question for administrator rights belong to Windows.
- While a game is in front, Alt belongs to the game, except with a number, Tab or Escape.
