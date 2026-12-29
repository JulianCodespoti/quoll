# Stage 5: the window manager

Tiling, workspaces and focus. This is the hardest stage: Windows was not made for it, and says little. Do it in the order below.

## Build, in this order

1. **A model that knows nothing of Windows.** Which window belongs to which workspace on which monitor, what floats, what fills the screen, what lies above what, and who has the
   keyboard. No calls to Windows, no clock. After every change one function restores all rules. Write down only what cannot be worked out: the window in use is
   *not* stored, it is the one used last on the workspace in view.
2. **The layout** (Hyprland's dwindle: each new window halves the one in use), pure as well: rectangles in, rectangles out, with the smallest size each window allows.
3. **Tests that play a contrary Windows** with chance: it ignores requests, answers late, puts other windows in front, closes things in between. A million random actions,
   and after each: every window in exactly one place, one window in use, nothing lost. Print the seed when it fails.
4. **Only now the real one.** Listen (`SetWinEventHook`), tell the model, then make the real windows look like it. Never the other way round.
5. Shortcuts from a keyboard hook on a thread of its own that does nothing but look up and pass on.

## What we learnt

- **Two copies of one truth was the cause of nearly half of all faults.** If you feel like writing "current window" into a second variable, stop.
- **Timers that guess what Windows will do next are the other cause.** Something Windows does tell has been overlooked.
- A window that comes to the front means one of three things: the user wants it, its program wants it, or Windows fills a gap because another closed. Decide this in one
  function, and nowhere else.
- Hide windows of other workspaces by cloaking, not by minimising or `SW_HIDE`; leave a note on each window saying where it belongs, for the shell that starts after a crash.
- `docs/windows-facts.md` of Graphite lists what else is waiting for you: unseen edges, Store frames, administrators, dialogs, programs that answer late.
- Dialogs belong to their window's workspace. A dialog that locks its window answers for it.

## Done when

- A million random actions pass, and with one rule taken out on purpose they fail.
- With real windows on a hidden desktop: open, close, move, group, switch, float, minimise, full screen, two monitors, one monitor gone and back.
- I have worked a day with it, and the list of what annoyed me is empty or in the tests.
