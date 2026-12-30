# Widgets

Everything on the bars and in the panels is a Lua file of its own. This page is the whole interface: what a file returns, the elements it
can show, the live data it can read, and what it can do. The files in [`shell/widgets`](../shell/widgets) are the best examples.

## Add a widget

1. Write `name.lua`: in `%APPDATA%/Tileshell/widgets` when it is for one PC, in `shell/widgets` when it is for everybody.
2. Add `"name"` to a list in `layout.lua` of the same folder. In yours, `right = { "name", "..." }` is enough: the dots stand for the shipped list.
3. Run `./tileshell.exe widget name` and look at `shots/name.png`. Errors name the file and line.

Nothing appears on the desktop. A running shell picks up saved files by itself; a file that fails to load leaves the old
version in place.

```lua
-- widgets/disk.lua
local disk = source.disk { drive = "C:" }

return {
  -- What the capsule shows. Return nil to hide the widget.
  view = function()
    if not disk.free_gb then return nil end
    return { icon("hard-drive", { size = 15 }), text(disk.free_gb .. " GB") }
  end,

  -- Optional. Opens when the capsule is clicked, or by a shortcut, also while the capsule is hidden.
  panel = {
    width = 300,
    view = function()
      return { gap = 10, text("Storage", { size = 17, weight = 600 }), text(disk.percent .. "% used", { color = "dim" }) }
    end,
  },
}
```

A widget may also have `on_click = function() end` (instead of opening the panel), `on_menu` for the right
button, and `on_scroll = function(up) end`, where `up` is positive away from the user. To open the panel from
`on_click`, call `action.toggle("name")`.

A widget's `view` receives the number of its monitor, counted from the left; only `workspaces` needs it.
`panel.view` receives the page it is opened on, once: `action.toggle("quick", "sound")`. Its second value is the monitor.

`action.toggle("appearance")` opens the built-in editor without requiring a capsule. The name `appearance` is reserved.

Views run again when a source they read changes, and after any of the widget's own handlers. Keep state
in local variables at the top of the file. It is lost when the file is saved or the shell restarts.
Sources start when a view first reads them and stop when none does, so read them inside `view`, and only
while the widget needs them: a view that reads a seconds clock runs every second. Handlers may read
sources too. A clock always has its values; anything slower may still be `nil`.

### Check it

- `./tileshell.exe widget name` draws the capsule, and its panel if there is one, at twice the size, cropped
  to them. It waits up to ten seconds for a widget that needs data before it shows.
- Add steps to try it out. They run in the order you write them, as often as you like: `--press "Start"`
  clicks the part that shows that text or that icon name, `--wait 5` lets five seconds pass, `--click`
  clicks the capsule, `--drag "Name" 80,20` takes a part of a board in the hand and moves it so far, and `--drop` also lets it go. For example `--press "Start" --wait 3 --press "Pause" --wait 4`.
- `--out shots/paused.png` saves the picture elsewhere, to compare several.
- `./tileshell.exe check` runs every view and every panel, once with your data and once with sources that have
  no values yet, and reports problems.

Handlers run for real, so do not `--press` something that changes the PC. `--game` draws it as if a game were in front.
With `TILESHELL_DISPLAYS=1` the monitors are shown as if every change were made, and nothing is. `TILESHELL_AGENTS` (folders with conversations of omp) and `TILESHELL_SHOTS` name other folders to read, for trying things
out and for pictures without anything private in them.

## Elements

Sizes are logical pixels. `row` and `column` hold other elements as list items; `nil` items are skipped,
so `condition and text("x") or nil` works. A `view` may return a plain list: a row for the capsule, a
column for the panel.

| Element | Use |
|---|---|
| `row { ... }`, `column { ... }` | Lay out side by side, or stacked |
| `grid { columns = 2, ... }` | Equal cells |
| `board { height = 120, ... }` | Its children lie where they say, by `x` and `y`, also on top of each other |
| `text(value, { ... })` | One line, cut with an ellipsis when it does not fit; `lines = 3` lets it take three |
| `icon(name, { ... })` | Any [Lucide](https://lucide.dev) icon; names are in `shell/assets/icons.tsv`. `solid = true` fills it |
| `ring(percent, { ... })` | A round gauge, 0 to 100. Children, such as a number, sit in its middle; `line` sets its thickness |
| `graph(list, { ... })` | A line through percentages; `source.cpu().history` is one |
| `slider(percent, { on_change = function(v) end, ... })` | `v` is 0 to 100; children sit on top of it. `line = 5` draws a thin track and thumb instead |
| `image(key, { size, radius, ... })` | A picture, by a key that a source gives: `icon` of a window or a tray icon, `art` of what is playing, `picture` of a screenshot or a monitor. `width` and `height` for one that is not square |
| `tile { icon, title, detail, on, on_click }` | A control-centre toggle, for a two-column `grid` |
| `button(label, { on_click, icon, primary, on, grow })` | A pill button. `primary` fills it with the accent; `on` marks the chosen one of several |
| `spacer()`, `divider()` | Take up the spare room; a hairline |

| Attribute | On | Meaning (default) |
|---|---|---|
| `gap` | row, column, grid | Space between children (8) |
| `pad` | row, column, grid | Space inside: one number, or `{ across, down }` |
| `width`, `height` | any | Fixed size |
| `grow` | any | Share of a row's spare width (0) |
| `align` | row, column | Across the direction: `start`, `center`, `end`, `stretch` (rows `center`, columns `stretch`) |
| `justify` | row, column, text | Along the direction: `start`, `center`, `end`. Give numbers in a table a `width` and `justify = "end"` |
| `fill`, `hover`, `radius` | any | Background, background under the pointer, corner radius |
| `on_click`, `on_menu`, `on_delete`, `on_scroll` | any | Handlers, `on_menu` for the right button, `on_delete` for the Delete key; give clickable parts `hover = "hover"` |
| `faded` | image | Drawn faintly, for something that is away for the moment |
| `x`, `y` | children of a board | Their place on it |
| `on_move` | any | It can be taken in the hand: `function(x, y, done)` hears how far it is from where it was taken, once per picture, and with `done` that it was let go. Draw it there; it does not lag behind the hand. A click stays a click |
| `drag` | any | A file that goes along when the part is dragged into another window |
| `carry` | any with `on_click` | On the bar: `true` when something the mouse carries, such as a file, does the same as a click by resting there |
| `color` | text, icon, ring, graph | A theme colour or `"#rrggbb"` |
| `id` | any | A name, for parts of a list; see Movement |
| `glide` | with `fill` | One highlight that moves between places; see Movement |
| `depth` | the outermost table | How deep a page lies; see Movement |
| `size` | text, icon, ring, image | 13 for text, 16 for icons and rings, 48 for images. Big numbers: 30 to 44 |
| `weight` | text | 400 to 700 (500) |
| `tabular` | text | Digits of equal width; use it for numbers that change |

Colours: `text`, `dim`, `faint`, `accent`, `violet`, `good`, `warn`, `bad`, `ink` (text on a light or accent
fill), and the surfaces `fill`, `fill_strong`, `hover`, `edge`.

## Movement

Say how things look now; the shell takes them there. Parts are found again after every change, and their
place, colour and value glide. New parts fade in, gone ones fade out, words dissolve into each other, and
`tabular` numbers change at once. Panels grow, shrink and turn into one another. No widget needs code for this,
but it can help:

- Give the rows of a list that changes an `id`, such as `id = "app " .. a.name`. Otherwise a part is known by its
  position, and a row that goes takes the place of the next. An `id` is found again anywhere in the widget: the
  volume slider travels between pages because both call it `"volume"`.
- `glide = "active"` on the one element that is chosen lets its background slide from choice to choice.
- A page's outermost table takes `id = "wifi"` and `depth = 1`. Deeper pages come from the right.

Sliders stay in the hand at the full rate of the screen, whatever `on_change` costs; it is called once per
whole percentage. They also follow the wheel.
On an open panel the arrows and Tab choose whatever has `on_click` or `on_change`, Enter presses it, Delete calls its `on_delete`,
and Left and Right move a slider: the chosen one, else the one under the pointer, else the first.
Show the new state in the same moment: the `action` functions do so by themselves, before Windows has answered.

`./tileshell.exe widget name --press "Sound" --during 60` draws a movement 60 ms after its start.

## Sources

Fields are `nil` until the first value arrives, and stay so on a PC without the device; `history` is always there. `every` is in seconds.

| Source | Fields |
|---|---|
| `source.clock()` | `time` ("14:05"), `hour`, `minute`, `day`, `month`, `year`, `weekday` (0 is Sunday), `day_name`, `month_name`, `unix` (seconds since 1970) |
| `source.clock { seconds = true }` | Also `second`; runs the view every second, but only while a view reads it |
| `source.cpu()`, `source.gpu()` | `percent`, `history` |
| `source.graphics()` | `temperature` of the graphics card, in degrees |
| `source.memory()` | `percent`, `used_gb`, `total_gb`, `history` |
| `source.disk { drive = "C:" }` | `percent`, `free_gb`, `used_gb`, `total_gb` |
| `source.battery()` | `present`, `percent`, `charging` |
| `source.uptime()` | `seconds` |
| `source.timers()` | `count`, `list` of `{ due, at, name }`, the next first: what search was asked to remind of (`timers.rs`) |
| `source.network()` | `online`, `kind` ("wifi", "ethernet", "none"), `name`; `tailscale` and `warp`, true while they are connected |
| `source.network { every = 2 }` | Also `down` and `up`, in bytes per second |
| `source.audio()` | `volume`, `muted`, `mic_volume`, `mic_muted`; `recent` for a moment after the volume changed |
| `source.media()` | `available`, `playing`, `title`, `artist`, `art` (for `image`) |
| `source.bluetooth()` | `available`, `on` |
| `source.workspaces()` | `list` of `{ index, name, screen, active, windows }`; each window has `id`, `icon` (for `image`), `focused`, `small` (minimised) |
| `source.wifi()` | `available`, `on`, `name`, `list` of `{ name, signal, secure, known, connected }` |
| `source.bluetooth_devices()` | `list` of `{ name, connected }`; costly, so only in a panel |
| `source.mixer()` | `outputs` of `{ id, name, active }`, `apps` of `{ id, name, volume, muted }`; only in a panel |
| `source.game()` | `running`, `front`, `name`, `since`. Games are those Windows has recognised, and those in Steam's and other game folders (`games.rs`) |
| `source.agents()` | `working`, `asking`, `finished`, `failed` (counts), `new`, `list` of `{ title, folder, state, question, since, new, pane }`; from the files [omp](https://github.com/can1357/oh-my-pi) keeps of its conversations, and, if it is installed, the tabs of Tern, a terminal that says which conversation runs in which tab (`agents.rs`) |
| `source.screenshots()` | `fresh` for a moment after a new one, `list` of `{ path, at, picture }`; the picture is 153 by 96 |
| `source.headset()` | `present`, `on`, `level`, `charging` of the HyperX Cloud III S; asked every two minutes (`headset.rs`) |
| `source.notices()` | `list` of `{ id, app, title, body, at, icon, ours }`, `unseen`, `quiet`, `muted` (names of apps) |
| `source.displays()` | `list` of `{ id, name, link, on, main, virtual, x, y, width, height, hz, turn, scale, hdr, modes, light, contrast, picture, ... }`, those that are off last; `saved` arrangements; `trial`, until when a change waits for "keep" (unix seconds); `error` (`displays.rs`) |
| `source.tray()` | `count`, `list` of `{ id, name, icon, admin, quits }`; `admin` when it runs as administrator, `quits` when it is a program that can be ended |
| `source.process { name = "x.exe", every = 10 }` | `running` |
| `source.ping { host = "laptop", every = 60 }` | `up`, `ms` |
| `source.http { url = "https://...", every = 600 }` | `ok`, `status`, `body`, `json` (a table when the body is JSON) |
| `source.command { line = "git status", every = 60 }` | `ok`, `code`, `output`, `json` |
| `source.file { path = "C:/x.json", every = 2 }` | `exists`, `text`, `json` |

Use a source made for the job before `command`: starting a program costs a thousand times more.

## Actions

`action.open(path, address or "ms-settings:page")`, `action.launch("App name")`, `action.run(command_line)`,
`action.copy(text)`, `action.toggle(widget, page)`, `action.search(text)`, `action.keys("win+shift+s")`,
`action.set_volume(percent)`, `action.step_volume(by)`, `action.toggle_mute()`, `action.toggle_mic()`,
`action.use_output(id)`, `action.set_app_volume(id, percent)`, `action.media("toggle" | "next" | "previous")`,
`action.bluetooth(on)`, `action.wifi(on)`, `action.wifi_scan()`, `action.wifi_join(name)`, `action.wifi_leave()`,
`action.tray(id)` opens it, with `"menu"` it shows its own menu, and `"quit"`, `"restart"` and `"force"` end the program, `action.agent(pane)` (shows its tab; without a pane, looks again), `action.ask_agent(words, folder, program)`,
`action.screenshot("copy" | "delete", path)`, `action.window_menu(id)`, `action.app("new" | "pin" | "unpin" | "quit", key)` (for the dock's menu), `action.show_volume()`, `action.notify(title, text)`,
`action.notice("open" | "dismiss" | "mute" | "clear" | "quiet", id)`, `action.close_apps { "code" }` (asks all but
these to close), `action.screens("only", "DELL")` and `action.screens("all")`,
`action.display(what, ...)` (below),
`action.task(title, powershell_line, words_while_it_runs)` (without a window; what it prints last becomes a notification), `action.wallpaper(file, ...)` (from left to right), `action.lock()`,
`action.power("sleep" | "restart" | "off" | "sign out")`, `action.shell("quit" | "restart" | "settings" | "admin on" | "admin off")`, and `wm(command)` for windows
([windows.md](windows.md)).

`action.display` is for monitors:

| Call | Does |
|---|---|
| `("set", list, trial)` | Sets all of them to a list like the one of `source.displays` (`id`, `on`, `main`, `x`, `y`, `width`, `height`, `hz`, `turn`, `scale`, `hdr`). With `trial` it goes back by itself after 15 seconds |
| `("keep")`, `("back")` | The answer to a trial |
| `("land", list, grip)` | Where all would lie if the first of the list were let go at its `x` and `y`: `{ [id] = { x, y } }`. Changes nothing |
| `("recall", ids)` | How these were when they were last on together, or `nil` |
| `("light", id, percent)`, `("contrast", id, percent)`, `("white", id, nits)`, `("wide", id, 0 or 1)` | Brightness and contrast of the monitor, white in HDR, managed colours |
| `("look")`, `("names")`, `("save")`, `("forget", n)` | Read everything again; write each name on its monitor; remember this arrangement, or forget the nth |

`action.toggle` also opens what is not a widget: `"search"`, `"clipboard"`, `"emoji"`, `"overview"` and `"snip"` (a screenshot).

A command in `commands.lua` is `{ title, icon, keywords, run }`. With `games = true` it stands for one command per game, and `run`
is told the game's name; with `takes = true` it gets whatever was typed, as "Ask an agent" does.
What cannot be taken back gets `sure = true`: Enter has to be pressed twice, and its keywords never bring it to the top.
`home` is the path of `%APPDATA%/Tileshell`, for scripts of your own beside `commands.lua`.

Lua's `string`, `table`, `math` and `utf8` are there, plus `format` (string.format) and `round` (halves go up). There is
no `io` or `os`.
