# A new widget

Build a widget for Graphite: **<what it should tell or do>**. Read `AGENTS.md` and `docs/widgets.md` first, and two widgets like yours in
`shell/widgets/` (`stats.lua` for numbers, `connections.lua` for services, `media.lua` for something that comes and goes, `displays.lua` for a large one).

1. **Settle what it is for.** One thing on the bar in as few words as possible; everything else in the panel. When has it nothing to say? Then its
   `view` returns `nil`. If the wish leaves this open, choose the calmest answer and say which.
2. **Where it lives:** `%APPDATA%/Graphite/widgets/<name>.lua` for one person, `shell/widgets/` only for something most people would want.
   Add its name to `layout.lua` of the same folder.
3. **Take the cheapest source that has the data.** A source made for the job costs nothing; `source.http` for the web, no more often than it changes;
   `source.command` starts a program every time, so only while a panel is open. Read slow sources inside the panel's `view`, not the bar's.
   A value may be `nil` until it arrives: say "Looking", never show a made-up number.
4. **Build it** with elements and theme colours only. Rows of a changing list get an `id`. No secrets in the file: read them from a file or variable
   of the user.
5. **Look at it.** `./graphite.exe widget <name>`, then open `shots/<name>.png` and judge it: does anything touch the edge, get cut, or stand out of
   line with the shipped widgets? Try every state with `--press` and `--wait`, and the ones that are hard to get (no network, empty, very long
   names) by feeding it such data for a moment.
6. `./graphite.exe check` without complaints.

Done when: you have looked at pictures of every state, it hides when it has nothing to say, and it costs nothing while the panel is shut. Say
which source it uses and how often it asks.
