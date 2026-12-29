# Windows and workspaces

Every monitor has its own workspaces 1 to 10. Windows tile in a spiral, as in Hyprland, and focus follows the mouse. The shortcuts are
in [`shell/keys.lua`](../shell/keys.lua), and **Super+K** shows them all. Super is the Alt key unless you change that.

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

## Commands

These work as `wm(command)` in Lua, as the third part of a line in `keys.lua`, and as `tileshell send wm <command>`. They act on the window
in focus.

| Command | Does |
|---|---|
| `focus left` (`right`, `up`, `down`, `next`, `previous`) | Focus another window, or the next monitor when there is none |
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

## What cannot be done

- Windows of programs that run as administrator cannot be moved, and shortcuts do not reach the shell while one has the focus.
  That is a rule of Windows. Ctrl+Alt+Del, the lock screen and the question for administrator rights belong to Windows too.
- While a game is in front, Alt belongs to the game, except with a number, Tab or Escape.
