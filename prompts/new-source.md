# A new source or action in the core

Give every widget **<the live data or the action>**. Read `AGENTS.md`, `docs/architecture.md`, and the nearest neighbour in `core/src/sources.rs` and
`core/src/act.rs`.

1. **Find out how Windows tells it.** Best is a callback or an event (`Feed::Event`), then a call of microseconds (`Feed::Poll`), last a slow one on a
   thread of its own (`Feed::Work`). Polling needs a reason that you write down. Measure what one reading costs and what it loads into the process
   (`tileshell state` before and after); what brings a large library with it belongs in the helper.
2. One module owns the calls to Windows. Values are plain: numbers, words, lists, `nil` for unknown.
3. An action returns at once: the slow part goes through `hands::give`, and `hub::assume` shows the outcome in the same moment.
4. Something that is not there (no battery, no Wi-Fi) is `available = false` or `nil`, never an error.
5. Describe it in `docs/widgets.md`; a test fails until you have. Show it in a widget, or give an example.

Done when: `pwsh check.ps1` passes, nothing runs while no widget reads it, and you can say what it costs at rest, measured.
