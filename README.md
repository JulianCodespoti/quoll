<h1 align="center">Tileshell</h1>

<p align="center">
  <strong>Replaces the Windows 11 taskbar and tiles your windows.</strong><br>
  Bars, search, a dock and a tiling window manager in one small, fast program, made to be shaped by you or your coding agent.
</p>

<p align="center">
  <a href="https://github.com/JulianCodespoti/tileshell/actions/workflows/ci.yml"><img src="https://github.com/JulianCodespoti/tileshell/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/JulianCodespoti/tileshell/releases/latest"><img src="https://img.shields.io/github/v/release/JulianCodespoti/tileshell?label=release&color=8ea2ff" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-8fdcaa" alt="MIT licence"></a>
</p>

<p align="center">
  <a href="#get-it">Get it</a> ·
  <a href="#give-it-to-your-agent">For your agent</a> ·
  <a href="docs/settings.md">Settings</a> ·
  <a href="docs/widgets.md">Widgets</a> ·
  <a href="docs/architecture.md">How it works</a> ·
  <a href="prompts/build-your-own/README.md">Build your own</a>
</p>

<p align="center">
  <img src="docs/images/desktop.webp" alt="Three tiled windows on a dark desktop with a slim glass bar above. In front, the search field: “timer 10 min tea” offers a reminder for 19:35.">
</p>

Tileshell takes the place of the Windows taskbar. Windows tile themselves as in Hyprland, everything you do more than once is a word in search, and what you see on
screen is a handful of small Lua files that change as you save them.

- **Small.** About 8 MB of memory, no graphics memory, next to nothing at rest. No Electron, no web view, no service, no account.
- **Quick.** Results are drawn about 2 ms after a key press, and moving windows reach 92 to 100 % of the frames of a
  240 Hz screen. A game beside it loses [nothing that could be measured](docs/performance.md).
- **One search for everything.** Apps, files, settings, open windows, `15% of 80`, `5pm london in tokyo`, `timer 10 min tea`, `restart spotify`, and your own commands.
- **A window manager that keeps its word.** Workspaces for each monitor, groups behind tabs, a scratchpad, an overview, and everything back in its place after a restart.
- **The small things too.** Notifications, clipboard history, emoji, screenshots, volume, a dock, and one panel for monitors, down to their brightness.
- **Make it yours.** Search **Appearance** or click the palette in Control Centre for six looks, live sliders and widget placement. [One small file](docs/settings.md#appearance) works for both you and your agent.
- **Made for agents.** A short [`AGENTS.md`](AGENTS.md), [prompts](prompts/README.md) for the usual tasks, and commands that let an agent see its work without touching your screen.

<p align="center">
  <img src="docs/images/panels.webp" alt="Panels: the control centre with network, sound and volume, a calendar, and the display settings with one monitor being dragged below the other.">
</p>

## Get it

You need Windows 11 on x64. In PowerShell:

```powershell
irm https://raw.githubusercontent.com/JulianCodespoti/tileshell/main/install.ps1 | iex
```

This puts it into `%LOCALAPPDATA%\Programs\Tileshell`, needs no administrator and starts nothing. Then:

| | |
|---|---|
| Start it | `& "$env:LOCALAPPDATA\Programs\Tileshell\tileshellw.exe" live` |
| End it | Search for **quit tileshell** and press Enter twice |
| If anything is stuck | `& "$env:LOCALAPPDATA\Programs\Tileshell\tileshell.exe" restore` gives the desktop back to Windows, whatever happened. No terminal? Ctrl+Shift+Esc, *Run new task* |
| Start with Windows | `& "$env:LOCALAPPDATA\Programs\Tileshell\tileshell.exe" autostart on` |

To update, run the first line again. To remove it:

```powershell
& ([scriptblock]::Create((irm https://raw.githubusercontent.com/JulianCodespoti/tileshell/main/install.ps1))) -Uninstall
```

To build it yourself, see [CONTRIBUTING.md](CONTRIBUTING.md); it takes one command.

> [!NOTE]
> The program is not signed yet, so Windows may warn about it, and Defender has once taken a fresh build for a virus: small, unsigned and listening for shortcuts looks
> suspicious. Releases are built by GitHub from this source, and [you can check that](SECURITY.md#what-you-download). Whether you trust it is up to you.

Do not run it beside another shell or tiling window manager.

## The first five minutes

Super is the **Alt** key here, where the thumb is. ([It can be the Windows key.](docs/settings.md))

| | |
|---|---|
| Tap **Windows** | Search |
| **Alt+1 … 0**, **Alt+Shift+1 … 0** | Go to a workspace; take the window along |
| **Alt+arrows**, **Alt+Shift+arrows** | Focus a neighbour; swap with it |
| **Alt+drag**, **Alt+right drag** | Move a window; size it |
| **Alt+T**, **Alt+F**, **Alt+W** | Float, full screen, close |
| **Alt+E** | Everything at a glance |
| **Alt+K** | All shortcuts |

Three habits change: **Alt+Tab** goes to the next workspace and **Windows+Tab** to the next window; **Alt+Left** no longer goes back in a browser (the button on
the mouse still does); and a combination with the Windows key that is not in the list does nothing. AltGr writes characters as always. You can
[give any key back](docs/settings.md). More in [docs/windows.md](docs/windows.md).

## Give it to your agent

Tileshell was built by one person and his coding agents, and is meant to be taken further the same way. Open Claude Code, Codex, omp, Cursor or
any other agent in this folder (or in the installed one, which has everything but the source code) and say one of these:

```text
Follow prompts/install.md and set Tileshell up on this PC.
```

```text
Follow prompts/make-it-mine.md. Look at what I use, ask me a few questions, and fit it to me.
```

```text
Follow prompts/appearance.md. Match this screenshot, but keep my clock centred and turn off motion.
```

```text
Follow prompts/new-widget.md. I want to see when the next tram leaves from my stop.
```

What an agent makes for you goes into `%APPDATA%\Tileshell`, apart from the program, so updates never touch it. It draws its widgets into pictures and
looks at them there; your screen stays yours. All prompts: [prompts/](prompts/README.md).

**Rather build your own?** [prompts/build-your-own](prompts/build-your-own/README.md) leads an agent from an empty folder to a desktop like this in ten stages, with what we
found out the hard way and a proof for each stage. And [docs/windows-facts.md](docs/windows-facts.md) lists what Windows does not tell anybody.

## A widget is one file

```lua
-- %APPDATA%/Tileshell/widgets/disk.lua
local disk = source.disk { drive = "C:" }

return {
  view = function()
    if not disk.free_gb then return nil end
    return { icon("hard-drive", { size = 15 }), text(disk.free_gb .. " GB") }
  end,
  panel = {
    width = 300,
    view = function()
      return { gap = 10, text("Storage", { size = 17, weight = 600 }), text(disk.percent .. "% used", { color = "dim" }) }
    end,
  },
}
```

Add `right = { "disk", "..." }` to your `layout.lua`; the dots stand for everything that is there already. Say how things look now; Tileshell animates the way there. All elements, live data and actions are in [docs/widgets.md](docs/widgets.md).

## What it changes

While it runs, Tileshell hides the taskbar and the desktop icons, switches off Windows' snapping and notification banners, and lets focus follow the mouse. All of
that comes back when you quit it. Two display settings stay changed: Windows no longer minimises what is on a monitor that goes,
and no longer moves windows to places it remembered when the monitor returns (`MonitorRemovalRecalcBehavior` and `RestorePreviousStateRecalcBehavior` under `HKCU\Control Panel\Desktop`).

It sends nothing about you anywhere. The only thing it fetches by itself are exchange rates, once a day at most. [More about what it sees](SECURITY.md).

## What it cannot do

- Windows of programs that run as administrator cannot be moved, and shortcuts do not work while one has the focus, unless you let the shell [run as administrator](docs/windows.md#as-administrator) too.
- The lock screen, Ctrl+Alt+Del and the question for administrator rights stay Windows' own.
- Its author uses it every day; for everybody else it is new. Expect rough edges, and [tell us](https://github.com/JulianCodespoti/tileshell/issues).

[Where it is going](ROADMAP.md) · [What has changed](CHANGELOG.md)

## Thanks

To [Hyprland](https://hypr.land) for how windows should behave, [Inter](https://rsms.me/inter/) and [Lucide](https://lucide.dev) for how it looks,
[mlua](https://github.com/mlua-rs/mlua) and [windows-rs](https://github.com/microsoft/windows-rs) for what it stands on. [All notices](THIRD_PARTY_NOTICES.md).

MIT licensed. Take it, change it, make it yours.
