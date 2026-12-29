# Changelog

What a user notices, newest first. The form is that of [Keep a Changelog](https://keepachangelog.com), the numbers follow
[Semantic Versioning](https://semver.org). While they begin with 0, a new minor version may change settings; it is then said here how.

## [Unreleased]

- [Switch by last use](docs/windows.md#switch-by-last-use) with an optional Alt+Tab window list. Tap to go back or hold to choose
  across workspaces and monitors. The shortcuts you already have stay the same.
- With focus following the mouse, search, Alt+Tab, workspace shortcuts and new apps use the monitor under the
  pointer. Hovering gives a window the keyboard without raising it over other windows.
- Alt+Tab uses the same wallpaper glass as search. The selected window and focus outlines follow the theme accent
  together. Set `active_to = "violet"` in `windows.lua` to keep the previous gradient.
- Appearance in search and Control Centre: six looks, live controls and one optional `appearance.ini` overlay for people and agents.
- Top or bottom bars, adjustable fonts, corners, wallpaper blur and motion. Saving no longer waits 60 ms, drops the panel or leaves the bar at its old height.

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
