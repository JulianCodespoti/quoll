# Stage 7: in place of Windows' own

After this stage nobody sees Windows' interface unless they ask for it. Each part is small; what is hard is that Windows keeps bringing its own back.

## Build, each with its way back

- **Taskbar**: hidden, its strip free, and your bar claims the top of the screen. Explorer shows it again whenever it likes, so make it perfectly clear instead of fighting over it.
- **Tray**: a window named like the taskbar in front of it receives every icon; keep a copy, pass everything on to Explorer with a time limit.
- **Notifications**: let Windows collect them, keep its banners away, show your own cards, never over a game.
- **Clipboard history and emoji** as parts of search. In memory only. Respect the marks of password managers.
- **Volume level, overview of all windows, screenshots, dock, control centre** for network, Bluetooth and sound.
- **Monitors**: place, size, rate, scale, rotation, brightness. A change that may leave the screen dark is made by a second process that takes it back after 15 seconds
  unless told to keep it.
- **Every chord with the Windows key** does something of yours or nothing.
- **`restore`**: one command that puts everything back, that works without a running shell and after a crash. Write it first.

## What we learnt

- Whatever talks to Explorer can stand still for seconds. Explorer held still on purpose must not stop you.
- Things you switch off for the session should be the kind that end with the session. Write down the few that do not, and tell the user.
- Try all chords with the Windows key by machine and look what appears. We had missed two of 46.

## Done when

- A day without the taskbar, and nothing was missing.
- `restore` after a killed process leaves the desktop as it was: compare two pictures.
- With Explorer frozen for five seconds the shell goes on answering.
