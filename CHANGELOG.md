# Changelog

What a user notices, newest first. The form is that of [Keep a Changelog](https://keepachangelog.com), the numbers follow
[Semantic Versioning](https://semver.org). While they begin with 0, a new minor version may change settings; it is then said here how.

## [Unreleased]

## [0.2.2] - 2026-12-30

- `tileshell admin on` runs the shell as administrator, so that windows of administrators tile, move with Super+drag and take shortcuts like
  all others. Windows asks once. What the shell opens keeps ordinary rights.
- The programs in the background can be restarted, quit and force quit: right-click one in the tray's list. For one that runs as
  administrator Windows asks first.
- An app that runs as administrator with only an icon in the tray, such as Handy, opens its window from search, the dock and shortcuts.

## [0.2.1] - 2026-12-30

- A new look for the Alt+Tab list: large live previews in the shape of their windows, sized to the monitor and also of windows on other
  workspaces, with the icon of each app and one light that glides to the choice. Only the chosen window is named.

## [0.2.0] - 2026-12-30

New:

- **Appearance**, in search and in Control Centre: six looks, live sliders, and where each widget goes. It writes one small file,
  [`appearance.ini`](docs/settings.md#appearance), that you or your agent can edit just as well.
- Bars at the top or the bottom, and your choice of font, corners, wallpaper blur and motion.
- [Switch by last use](docs/windows.md#switch-by-last-use) with an optional Alt+Tab window list. Tap to go back or hold to choose
  across workspaces and monitors. The shortcuts you already have stay the same. By
  [@dominic-codespoti](https://github.com/dominic-codespoti).

Different from before:

- With focus following the mouse, search, Alt+Tab, workspace shortcuts and new apps use the monitor under the
  pointer. Hovering gives a window the keyboard without raising it over other windows; a click raises it.
- The border of the window in use has one colour, your accent. Set `active_to = "violet"` in `windows.lua` to keep the gradient.
- Saved settings show at once, and an open panel stays open. What is saved while the shell starts is no longer missed.
- Sizes have limits now: in `windows.lua` `gaps_in` up to 40, `gaps_out` up to 64 and `border` up to 10; those for `theme.lua` are in
  [the table](docs/settings.md#appearance). A widget may be on a bar only once. `tileshell check` names whatever does not fit.

## [0.1.0] - 2026-12-29

The first public version.

- Bars on every monitor, each at its own scale, made of Lua widgets: workspaces, clock, notifications, timers, coding agents, screenshots,
  media, games, connections, microphone, headset, system load, displays, tray, control centre.
- Search for apps, settings, files, sums, units, money, times and dates, timers, commands and open windows.
- A tiling window manager with workspaces for each monitor, groups behind tabs, a scratchpad and focus that follows the mouse.
- A dock, an overview of all windows, clipboard history, emoji and screenshots.
- A panel for monitors: drag them into place, set size, rate, scale, rotation, colour and brightness.
- Your own settings in a folder apart, laid over the shipped ones.
- Prompts for coding agents: to set it up, to fit it to you, to extend it, and to build your own from nothing.
