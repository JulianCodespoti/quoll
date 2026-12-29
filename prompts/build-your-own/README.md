# Build your own

Ten prompts that lead a coding agent from an empty folder to a desktop shell for Windows. They hold what we know now and wish we had known on the first
day: what to build in which order, what goes wrong, and how to prove that a stage is done before the next begins.

| Stage | You have afterwards |
|---|---|
| [0 Ground rules](0-ground-rules.md) | An empty project that measures itself and cannot disturb your desktop |
| [1 Pixels](1-pixels.md) | Sharp text, icons and glass in a window, for a few megabytes |
| [2 Widgets](2-widgets.md) | A bar whose every part is a small script, taken over as you save it |
| [3 Panels and movement](3-panels-and-movement.md) | Panels that open in 3 ms and glide at the full rate of the screen |
| [4 Search](4-search.md) | Apps, files, settings, sums and commands on every key press |
| [5 Window manager](5-window-manager.md) | Tiling, workspaces and focus that never disagree |
| [6 Moving windows](6-moving-windows.md) | Windows that glide without a dropped frame |
| [7 In place of Windows' own](7-in-place-of-windows.md) | Taskbar, tray, notifications, clipboard, overview, screenshots, monitors |
| [8 Survive](8-survive.md) | Crashes, restarts, games, sleeping monitors |
| [9 Break it](9-break-it.md) | Something you can trust all day |

## How to run them

1. Make an empty git repository and copy this folder into it as `plan/`, together with [`break-it.md`](../break-it.md) (put your own project's name in) and
   [`windows-facts.md`](../../docs/windows-facts.md).
2. Start a new conversation for each stage: "Read `plan/0-ground-rules.md` and everything that is there already, then do stage N." A fresh head
   with the written rules does better than a long one that half remembers.
3. **Do not go on before "Done when" is true and you have seen it yourself.** Each stage stands on the one before.
4. After stages 5, 7 and 9, hand the result to another agent that has not seen the code, with `break-it.md`.

## Bend it

The stages say what has to be true, not how it must look. Before stage 0, tell your agent what is different for you, for example:

> We build this in Zig instead of Rust. No window manager: skip stages 5 and 6. The look is paper, not glass: light, serif, no shadows. One monitor.

Stages 0 to 4 make a complete bar with search by themselves. 5 and 6 are more than half of the work. When your agent is stuck on Windows, give it
`windows-facts.md`; when it wants to see how something was solved, this repository is MIT licensed.
