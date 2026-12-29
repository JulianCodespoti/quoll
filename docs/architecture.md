# How it works

One Rust program without a framework. It draws every pixel on the processor, hands the result to Windows as layered windows, and lets
Windows' compositor do whatever moves. What it shows is decided by Lua files. There is no graphics device, no web view, no service
and no code in other processes.

```
           Windows' notices, keys, mouse
                       │
 core/src/  win keys wm(hook)          main thread, never longer than 4 ms
                       │
          ┌────────────┴────────────┐
          │                         │
   app.rs + app/*              wm.rs ──── desk.rs   what should be (knows nothing of Windows)
   bars, panels, search,         │  └──── tile.rs   the layout
   dock, notifications           │
          │                    wnd.rs, stage.rs, ring.rs   making Windows look like it
   script.rs ── shell/*.lua
   hub.rs, sources.rs   live data
   ui.rs, motion.rs     elements → a list of things to draw, and the way there
   gfx.rs, text.rs, icons.rs, glass.rs   pixels

 beside it:  hands.rs   a thread for calls that may take Windows a while
             helper.rs  a second, short-lived copy of the program for heavy work: app list, icons, pictures, file index
             a guard    a third copy that waits for the shell to end, puts the desktop back, and starts it again after a crash
```

Every source file begins with a few lines that say what it is for; `Get-ChildItem core/src/*.rs | % { $_.Name; Get-Content $_ -TotalCount 4 }` is the
quickest map.

## From Lua to pixels

A widget's `view` returns a tree of elements. `script.rs` runs it and notes which sources it read, so it runs again only when one of
those changes; a source nobody reads stops. `ui.rs` lays the tree out into a flat list of items (rectangle, text, icon …) and places to
click, each with a key that stays the same from one run to the next. `motion.rs` compares the new list with the old one: places, colours
and values glide, what is new fades in, what is gone fades out, and only the pixels that changed are drawn again.

Glass is a copy of the wallpaper, blurred once by the helper to 160 × 90 and stretched when drawn, so it costs nothing at rest.

Every bar, panel and dock is as large as its own monitor wants it (`App::on`).

### Appearance

`ReadDirectoryChangesW` wakes the existing folder watch. Drain queued names without a timer; merge the data-only `appearance.ini`
using `shell/looks.lua` over the normal Lua tables. Validate theme, layout and windows together. `app/appearance.rs` resizes and
repositions the existing layered surfaces, remaps the open panel by widget and monitor, and presents the new frame without a hide/show.
The centred `shell/customise.lua` panel exists only on demand. Its controls submit the same text as a file edit, in memory during a drag;
a sibling-file rename commits the gesture. Disk echoes don't start a second redraw. Extra blur is two sliding sums on the wallpaper map.

## Who has what: `desk.rs`

`desk.rs` alone holds where every window belongs, which monitor and workspace are in use, and who has the keyboard. It knows nothing of
Windows and has no clock. Only the least is written down; the window in use, what is seen, where it lies and what is above what are worked
out from it every time, so they cannot disagree. `wm.rs` tells it what has happened and then makes the real windows look like it.

It was not always so. Of 98 faults found by reviews, 43 were one mistake made many times: the same thing kept in several places, twelve
functions to keep them together, and six timers guessing what Windows would do next. Hence three rules:

- Never keep any of it a second time.
- Never let a timer decide it. Three things are left to time, for Windows says nothing about them: a program has 8 s to show the window
  the user has asked for, 1 s to come forward after a click, and a window nobody sees has to give the keyboard back after 250 ms. None
  of them decides where a window belongs.
- `Wm::keyboard`, which runs after every event, is the only place that gives a window the keyboard, and `Keyboard::judge` the only one
  that decides what a change of the window in front means: the user, the program, or Windows filling a gap. Something of the shell's that
  opens only has to be named in `App::holder`.

Its tests play a contrary Windows that ignores, delays and contradicts, at random (`$env:ROUNDS = 2000; cargo test --release desk` is a million
actions). `bench soak` then does the same with the real one.

## What moves

A window that is resized in every frame makes its program draw in every frame, which few can do smoothly. So while anything moves,
`stage.rs` covers the monitor with live copies of the wallpaper and the windows. Windows' compositor moves those on the graphics card, and the
real windows get their new sizes below, one every other frame, for several at once cost the compositor 20 ms. The copies stay registered
while nothing moves, and the stage opens as soon as Super goes down, for a sleeping compositor is late with its first frames. A game is
never copied.

The coloured edge of the focused window (`ring.rs`) is four thin strips; during movement it is made of copies too, so that it moves in the
same frame as its window.

## Windows out of sight

Windows on other workspaces are cloaked through the interface Explorer's own virtual desktops use, so programs notice nothing. Each window
carries a note of its workspace, so a shell started after a crash finds everything again.

## Search

`apps.rs` lists apps from the Start menu, shortcuts, Steam, Epic, `Games` folders and Windows' list of installed programs, and settings from
the list Windows ships for its own search. `index.rs` finds files: a helper reads each drive once, and after that only the folders that
Windows' change journal names. There is no service, and the index is in memory only while search is open. `calc.rs` solves sums, units
and money, `when.rs` times and dates, `timers.rs` keeps timers and reminders, `app/quit.rs` ends or restarts an app.

## In place of Windows' own

| | |
|---|---|
| Taskbar | Made perfectly clear and set to hide itself, for Explorer shows it again whenever it likes (`wnd.rs`) |
| Tray icons | Programs send them to whichever window carries the taskbar's name, so ours does, and passes everything on (`tray.rs`) |
| Notifications | Windows goes on collecting them while its "do not disturb" keeps its banners away; the shell shows them (`notices.rs`) |
| Clipboard history | Text in memory only, pictures in the cache until the shell ends. What a program marks as secret is not kept (`clips.rs`) |
| Overview, screenshots | Hold no pictures: the compositor shows the copies (`app/overview.rs`, `app/snip.rs`) |
| Displays | A list for `SetDisplayConfig`. A helper makes the change, and one that may leave the screen dark goes back by itself unless the shell says to keep it (`displays.rs`) |
| After a restart | A list of what is open, left alone while Windows shuts down; at the next logon apps go back to their workspace, place and split (`session.rs`) |

## Memory

About 8 MB, held there on purpose:

- Libraries that are needed once (pictures, the app list, shell interfaces) are loaded in the helper, never in the shell.
- Blocks from 32 KB on get pages of their own (`pages.rs`), and the manifest asks for the segment heap. Before that the heap held 9.7 MB
  for 2.9 in use and grew with every hour. `tileshell state` prints both numbers.
- Pictures are kept at the sizes in use only, and go when what showed them closes.
- Threads get small stacks, and end when there is nothing to do.
