# Security

Please report a weakness privately: <https://github.com/JulianCodespoti/graphite-shell/security/advisories/new>. Not in an issue. You will hear back within a few
days, and be named in the notes if you like. Only the latest release is repaired.

## What Graphite can do on your PC

It is a shell, so it sees a great deal. This is what it does with it:

- **Keys.** A keyboard hook looks each key up in the list of shortcuts and passes it on. Nothing typed is written down or sent anywhere.
- **Clipboard.** The history lives in memory, pictures in the cache until the shell ends. What password managers mark as secret is not kept.
- **Notifications.** Read through Windows' own interface and shown. Not stored.
- **Files.** Names only, for search, in `%LOCALAPPDATA%\Graphite`.
- **The network.** Exchange rates from `open.er-api.com`, at most once a day, after search was used. The weather widget, which is off, asks `api.open-meteo.com`. What your own widgets
  and commands ask for. There is no telemetry and no check for updates.
- **Rights.** It runs as you, never as administrator, installs no service and loads nothing into other programs.

**Settings are programs.** A `.lua` file in `%APPDATA%\Graphite` can start anything that you can. Read a widget from somebody else before you use it, and have your agent read
it with you.

## What you download

Releases are built by GitHub from the tagged source, not on anybody's PC. They are not signed, but you can check where they come from:

```powershell
gh attestation verify graphite-0.1.0-windows-x64.zip --repo JulianCodespoti/graphite-shell
```
