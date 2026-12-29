# Stage 0: ground rules

Set up the project for a desktop shell on Windows 11, and write down the rules every later stage follows. Nothing is drawn yet.

## Decide with me first

Ask, with your recommendation: the language (we used Rust for the program and Lua for what people change), what the shell should replace (only a bar, or also the
taskbar, search and window management), how it should look in three adjectives, which laptop or system it should feel like, and what must never suffer
(for us: games).

## Build

- A program with subcommands. `live` is the only one that ever appears on screen, and only the user starts it.
- **A way to work without the desktop**, before anything else: drawing into memory and saving a picture; windows far outside every monitor for timing; and for tests a
  desktop of their own (`CreateDesktop`) that nobody sees. You and I share one PC. If testing needs my screen, you will do it too rarely.
- **A benchmark** that starts the program, plays one fixed scenario, and records: private memory, processor time at rest, wake-ups, time to the first frame,
  key press to new pixels, how many of the screen's frames were delivered, the longest gap, graphics memory.
- **`budgets.json`** with a limit for each, and a check that fails when one is exceeded. Ours: 10 MB for the whole shell, 1 ms of processor per second at rest, 3.5 ms from key to
  pixels, 60 ms to start, 0 MB on the graphics card.
- One command that builds, tests, checks and measures.
- `AGENTS.md` with the rules below in the words of this project.

## Rules for every stage

1. The main thread never waits: 4 ms at most (one frame at 240 Hz). Slow calls go to another thread, heavy work to a short-lived second process, whose
   libraries and memory are gone when it ends.
2. Nothing polls where Windows can tell. At rest the program sleeps.
3. No code in other processes, above all not in Explorer.
4. No graphics device in this process. Creating one costs 50 MB; Windows' compositor moves things for free.
5. One fact is written down in one place.
6. Real data only. What is unknown is shown as unknown.
7. A fault is first made to happen, then repaired.
8. Say what you could not check.

## Done when

- The one command passes on an empty program, and a budget lowered on purpose makes it fail.
- A picture can be made of something drawn, without a window on my screen.
- `AGENTS.md` fits on two pages.
