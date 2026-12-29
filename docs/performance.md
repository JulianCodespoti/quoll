# Performance

Tileshell is held to numbers. [`bench/budgets.json`](../bench/budgets.json) has the limits, and `pwsh check.ps1 -Desktop -Bench` fails when
one is exceeded (without `-Desktop`, those about windows and games are left out). The figures below are from one PC (Ryzen 7 7800X3D, RTX 4070, 2560 × 1440 at 240 Hz, Windows 11 build 26200, December
2026); yours will differ, so compare a change only with your own numbers from before it.

## At rest

| | |
|---|---|
| Private memory, everything on, two monitors | 8.3 MB |
| Processor time | 0.5 ms per second |
| Graphics memory | none |
| Processes | the shell, and a guard of under 2 MB that puts the desktop back if the shell dies |

## In use

| | Median | 95th percentile |
|---|---|---|
| Key pressed in search → new results drawn | 2.2 ms | 2.9 ms |
| Search opens | 2.5 ms | 3.2 ms |
| Control centre opens | 2.1 ms | 2.7 ms |
| Program start → first frame | 26 ms | 26 ms |

## Moving windows

From a real key press to the first changed frame Windows shows, how many of the 240 frames a second arrive during the movement, and
the longest gap between two of them (4.2 ms is perfect). Medians:

| | First change | Frames | Longest gap |
|---|---|---|---|
| Switch workspace | 7.7 ms | 100 % | 5.6 ms |
| Move a window by key | 4.7 ms | 100 % | 5.5 ms |
| Size a window by key | 4.4 ms | 100 % | 4.9 ms |
| Open a window | 5.7 ms | 96 % | 8.3 ms |
| Close a window | 7.1 ms | 100 % | 6.8 ms |
| Drag a window | 2.4 ms | 95 % | 8.4 ms |
| Size a window by hand | 11.8 ms | 92 % | 8.9 ms |

## Games

A full-screen Direct3D program, in turns with and without the shell: 348.0 against 348.0 frames a second, 337.7 against 337.9 in the
slowest hundredth, and no added delay for keys or the mouse that could be told from chance.

## Measuring

`pwsh check.ps1` builds the tool; run it from the root as `./target/release/bench.exe`.

| | |
|---|---|
| `python bench/reload.py` | Atomic rename to completion of the next parked frame (including watcher, reload and layered-window submission), with a disposable overlay. Six warm-ups then 60 samples per scenario. `--scenario click` measures a posted preset click through save and submission; `--scale 1.5` exercises 150% scaling. Does not time physical scan-out, Explorer work-area negotiation or real client resizing |
| `bench run` | One scripted scenario in windows far outside the screen: starting, typing, opening, animating, resting. Safe while the PC is used, but close games |
| `bench live` | The whole shell with its window manager on a hidden desktop: memory and work at rest |
| `bench windows` | Presses real keys and counts the frames Windows really shows, with desktop duplication. Needs the screen; nobody may touch the PC, and it stops when somebody does |
| `bench game` | Plays the full-screen program |
| `bench soak --actions 1000 --seed 7` | **Takes over keyboard, mouse and screen, so save your work and close everything first.** Not speed but truth: random actions with real keys, a real mouse and three programs. After each burst it checks where every window is, what is on top and who has the keyboard. `OFTEN=95` favours one kind of action, which finds rare meetings in minutes instead of hours |
| `tileshell feel` | Drags sliders and turns pages like a hand with a fast mouse, and says how evenly that is drawn |

The last long soak run on the author's PC: 10,054 actions, one moment with something wrong. Before the rules about windows were moved into
one file (`desk.rs`) it was 27 in 700.
