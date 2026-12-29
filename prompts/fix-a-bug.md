# Fix a bug

Fault: **<what happens, what should happen, how to get there>**. Read `AGENTS.md`, then `docs/architecture.md`. For anything about windows, focus or
monitors also `docs/windows-facts.md`.

1. **Make it happen first**, in the smallest way: a test in `desk.rs` for where windows belong and who has the keyboard (it knows nothing of Windows, so
   you can play any contrary order of events), a test in `core/tests/` for clicks, keys and real windows on a hidden desktop, `tileshell widget` for how
   something looks, `tileshell find` for search. If you cannot make it happen, say so and collect facts (`tileshell state`, the log); do not
   repair a guess.
2. **Ask why it could happen at all**, until you reach the place that decides. Look for siblings: where else is the same mistake possible?
3. **Repair the cause there.** Not a second place that corrects the first, not a delay, not a retry. If you feel the need for a timer, something that
   Windows does tell has not been listened to.
4. The test from step 1 passes now, and fails again without your change.
5. `pwsh check.ps1`. For windows and focus also `$env:ROUNDS = 500; cargo test --release desk; Remove-Item Env:ROUNDS`.

Done when: a short account says what the cause was, why the change removes it, which test would catch it, and what you could not check here
(several monitors, games, speed).
