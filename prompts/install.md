# Set Tileshell up on this PC

You are setting up Tileshell, a desktop shell that takes the place of the Windows taskbar, for the person in front of this PC. They may not be a
programmer. Read `AGENTS.md` and the README first. Go one step at a time, say in one sentence what comes next, and never leave them without a way back.

1. **Look before you touch.** Check that this is Windows 11 on x64 (`[Environment]::OSVersion.Version.Build` of 22000 or more, `$env:PROCESSOR_ARCHITECTURE`). Look whether another shell or tiling
   window manager runs (komorebi, GlazeWM, YASB, Zebar, Seelen UI, ExplorerPatcher, StartAllBack, Windhawk). Two of a kind get in each other's way: if
   there is one, tell them and ask which is to stay. Do not end or remove it yourself.
2. **Say what will change**, before anything does: the taskbar and the desktop icons are hidden, windows tile themselves, focus follows the
   mouse, Windows' snapping and notification banners are off, and Alt becomes the key for shortcuts. All of it goes back when Tileshell is
   quit; only two display settings stay changed (README, "What it changes"). Ask for a yes.
3. **Get it.** Either the latest release with `install.ps1`, or from source with `pwsh check.ps1` (needs Rust and the Visual Studio build tools; the
   first build takes a few minutes). If Defender takes the program away, say so plainly, point to the README's section on it, and let them
   decide. Never switch protection off yourself.
4. **Try it without the screen first**, from the folder of the program (`cd "$env:LOCALAPPDATA\Programs\Tileshell"` after an install):
   `./tileshell.exe check`, then `./tileshell.exe widget quick` and look at `shots/quick.png`.
5. **Tell them the way out before you start it:** search for "quit tileshell" and press Enter twice. If anything is ever stuck, the
   full path of `tileshell.exe` with `restore` behind it, in any terminal or under *Run new task* in the Task Manager (Ctrl+Shift+Esc). Write that line down for
   them, and have them say that they have it.
6. **Start it:** `./tileshellw.exe live`. Then ask them to try four things and tell you what happens: tap the Windows key and type an app's name;
   open two windows; Alt+2 and Alt+1; Alt+K for all shortcuts. Read `./tileshell.exe state` and `%LOCALAPPDATA%\Tileshell\log.txt` beside it.
7. **When they are happy:** `./tileshell.exe autostart on`. Otherwise undo what you did and say that you have.

Done when: they have used it for a minute, know how to end it, and the log has no errors. Offer `prompts/make-it-mine.md` next.
