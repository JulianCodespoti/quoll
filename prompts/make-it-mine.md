# Make Tileshell mine

Fit Tileshell to the person you work for. Read `AGENTS.md` and `docs/settings.md` first. Everything you write goes into `%APPDATA%/Tileshell/`, never
into `shell/`: that belongs to everybody and is replaced by updates.

**Find out before you ask.** You can see most of it: `./tileshell.exe config` (what is set now), installed apps and pinned ones, the default browser
and terminal, monitors (`./tileshell.exe screens`), folders with projects. Do not read private files, mail or browser history for this.

**Then ask at most five questions, in one go**, with your guess for each, such as:
- Which three to five apps are open all day? (dock, shortcuts, workspaces of their own)
- Should windows tile, or float until you say otherwise? Should focus follow the mouse?
- Is Alt a good key for shortcuts, or does a program you use need it? (`super = "win"`)
- What do you do every day that takes more than one step? (these become search commands)
- Dark and calm as it is, or another accent colour or wallpaper?

For appearance, follow [appearance.md](appearance.md): `appearance.ini` overrides colours, spacing and widget lists without touching Lua.

**Write only what differs from the shipped files**, with a short comment where a choice is not obvious: `keys.lua`, `commands.lua`, `dock.lua`,
`windows.lua`, `theme.lua`, `layout.lua`, and widgets. Before you invent something, look whether it exists: `./tileshell.exe find <words>`.

**Prove it.** `./tileshell.exe check`; `./tileshell.exe config` shows your files as "yours"; `./tileshell.exe find` puts each new command first for the
words they would type, and their old searches still find what they did; pictures of every widget you touched, which you have looked at. A running shell
takes the files over by itself.

Done when: you have shown them the pictures and a list of at most ten lines of what is different now, and how to change each. Keep the folder in a git
repository of its own if they use git. Never put it into this one.
