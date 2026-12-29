# Where this is going

What would make the biggest difference next, roughly in order. Take one: say so in an issue first, so that two people do not do the same.

**Wanted**

- [ ] **Other coding agents in the agents widget.** It reads omp's conversations today (`core/src/agents.rs`). Claude Code and Codex keep theirs in files too.
- [ ] **Other headsets.** The charge is read from one model (`core/src/headset.rs`); the way there is the same for many.
- [ ] **ARM64 and Windows 10.** Untested. It may need little.
- [ ] **A signed program**, so that Windows does not warn.
- [ ] **Languages.** Everything is in English, also what search understands.
- [ ] **Touch and tablets.** Nobody has tried.

**Known, and not solved**

- Switching workspaces begins one picture later than moving a window (7.7 against 4.7 ms). The cause is not known. Tried in vain: hiding the real windows later, fetching
  pictures of hidden windows ahead, leaving everything but the picture for later.
- A window that closes is gone at once; under Hyprland it fades. Windows drops its picture together with the window.
- One file search in twenty takes 33 ms instead of 4.
- A window that comes back from the tray and is then floated by key lies in the place of its tile instead of its old free spot.
- An agent that has ended its turn and waits for a command of its own counts as finished.

**Not planned**

- Anything that needs code inside Explorer or another program.
- A web view, an account, or telemetry.
