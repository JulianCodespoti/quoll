# Teach search something

Make **<what I do often>** one search away in Tileshell. Read `AGENTS.md`, `docs/settings.md`, and the end of `docs/widgets.md` (commands and actions).

1. Do it by hand once and write down each step, or look for the script somebody used the last time.
2. Is it there already? `./tileshell.exe find <the words I would type>`.
3. Write it into `%APPDATA%/Tileshell/commands.lua`: a `title` that says what happens, `keywords` with the other words one would type, and `run`.
   More than one step becomes a PowerShell script beside it, started with `action.task`; its last line is what the user reads as a notification,
   so it says what came of it, also when it failed.
4. What cannot be taken back gets `sure = true`, and the script has a `-Try` that says what it would do. Never test the real thing without asking.
5. Check with `find`: the new command is first for its words, and does not push itself before anything else for others ("stop", "back", "re").

Done when: I can type two words and press Enter, and you have run the script in every way that does no harm.
