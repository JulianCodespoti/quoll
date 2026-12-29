# Contributing

Thank you for looking. Small things are as welcome as large ones: a word search does not know, a sentence nobody understands, a monitor that behaves
oddly.

## Set up

You need Windows 11, [Rust](https://rustup.rs), the C++ build tools of Visual Studio (Rust's installer offers them), and
[PowerShell 7](https://aka.ms/powershell).

```powershell
git clone https://github.com/JulianCodespoti/tileshell
cd tileshell
pwsh check.ps1
```

That builds `tileshell.exe`, runs every test and loads every widget. Nothing appears on your screen.

## With an agent, or without

Most of Tileshell was written by coding agents. [`AGENTS.md`](AGENTS.md) is what they read first, [`prompts/`](prompts/README.md) has tasks to hand to
them, and both are just as good for people. If you use one, you answer for what it wrote: read every line, try it, and say in the pull request what
nobody has checked.

## What makes a good change

- **One thing at a time.** An issue first when it is large or changes how something feels.
- **A fault is made to happen before it is repaired**, best as a test.
- **It is for everybody.** What fits only you belongs into `%APPDATA%\Tileshell` ([docs/settings.md](docs/settings.md)). Widgets you are proud of are welcome in
  [Discussions](https://github.com/JulianCodespoti/tileshell/discussions); one that many ask for moves into `shell/`.
- **It costs nothing at rest** and keeps to `bench/budgets.json`.
- `pwsh check.ps1` passes. GitHub runs the same script.

Speed, games, several monitors and real restarts cannot be tested on GitHub's machines. Say what you have tried and on what.

## Releases (for maintainers)

Move what is under *Unreleased* in `CHANGELOG.md` to the new version, set it in `Cargo.toml`, run `cargo check --workspace` so that `Cargo.lock` follows, and commit. When
CI is green, push a tag `v1.2.3`. GitHub builds, checks, attests and publishes it.
