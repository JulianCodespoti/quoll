# Security

Please report a weakness privately: <https://github.com/JulianCodespoti/tileshell/security/advisories/new>. Not in an issue. You will hear back within a few
days, and be named in the notes if you like. Only the latest release is repaired.

## What Tileshell can do on your PC

It is a shell, so it sees a great deal. This is what it does with it:

- **Keys.** A keyboard hook looks each key up in the list of shortcuts and passes it on. Nothing typed is written down or sent anywhere.
- **Clipboard.** Text lives in memory. Pictures are files in the cache until the shell ends. What password managers mark as secret is not kept.
- **Notifications.** Read through Windows' own interface and shown. Not stored.
- **Files.** Names only, for search.
- **What you open.** How often you chose something in search, so that it rises; which apps and folders are open and where, so that they come back after a restart; timers
  and reminders. In small files in `%LOCALAPPDATA%\Tileshell` (`usage.tsv`, `session.tsv`, `timers.tsv`), which you can read and delete.
- **Conversations with omp.** The agents widget reads the title and the last lines of the files in `~/.omp/agent/sessions`, to say who waits for you. It keeps nothing of them.
  Without omp, or without the widget in `layout.lua`, it reads nothing.
- **The network.** Exchange rates from `open.er-api.com`, at most once a day, after search was used. The weather widget, which is off, asks `api.open-meteo.com`. What your own widgets
  and commands ask for. There is no telemetry and no check for updates.
- **Rights.** It runs as you, installs no service and loads nothing into other programs. It is not administrator unless you say `tileshell admin on`.

**As administrator** it can move windows of administrators and hear the keyboard over them. So that nobody else gains by it, the program then runs from
`C:\Program Files`, where only administrators can change it; whatever it opens, widgets' commands and scripts included, has ordinary rights; and it writes files with
ordinary rights where others could lead it astray. What remains: a program that can change your settings could have the shell press keys in, or close, a window of an administrator. If you do
not need it, leave it off.

**Settings are programs.** A `.lua` file in `%APPDATA%\Tileshell` can start anything that you can. Read a widget from somebody else before you use it, and have your agent read
it with you.

## What you download

Releases are built by GitHub from the tagged source, not on anybody's PC. They are not signed, but you can check where they come from:

```powershell
gh release download v0.2.1 --repo JulianCodespoti/tileshell --pattern "*.zip"
gh attestation verify tileshell-0.2.1-windows-x64.zip --repo JulianCodespoti/tileshell
```

`install.ps1 -Zip <that file>` then installs exactly this one.
