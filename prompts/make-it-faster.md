# Make it faster, or smaller

Goal: **<what feels slow, or which number>**. Read `AGENTS.md`, `docs/performance.md`, `docs/architecture.md`.

1. **Measure first, on this PC, more than once.** `pwsh check.ps1 -Bench` for the shell itself. `-Desktop` for windows and games needs a screen nobody uses:
   ask. Write down the numbers and how far apart two equal runs are; a gain smaller than that is none.
2. **Find where the time goes** before you change anything. `graphite state` lists what held up the main thread and what each heap holds.
3. One change at a time, measured in turns with the version before (A, B, A, B), not one after the other.
4. Look at what it costs elsewhere: a cache is memory, a thread is a stack, a later picture is a worse gap.
5. Keep only what is clearly better, and write down what you tried in vain and its numbers: that saves the next one a day.

Do not touch `bench/budgets.json` to make a check pass. When a number has become clearly better, propose a tighter limit.

Done when: a table shows before and after with the spread, and `pwsh check.ps1` passes.
