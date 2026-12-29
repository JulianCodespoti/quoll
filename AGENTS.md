# Tileshell

A desktop shell for Windows 11: bars, search, panels, a dock, notifications, and a tiling window manager that behaves like
Hyprland. It takes the place of the taskbar. The core is one Rust program that draws on the processor and holds about 8 MB;
everything it shows is set by Lua files. This page is what an agent needs to know before touching anything. The tasks people
hand to agents are in [`prompts/`](prompts/README.md).

## Where things are

| Path | Holds |
|---|---|
| `shell/` | What ships: `layout.lua` (what is on the bars), `theme.lua`, `keys.lua`, `windows.lua`, `dock.lua`, `banner.lua`, `commands.lua` (what search can do) |
| `shell/widgets/` | One Lua file per widget. Reference: [docs/widgets.md](docs/widgets.md) |
| `%APPDATA%/Tileshell/` | The same files again, for one person's PC, laid over the shipped ones. **Not in this repository.** [docs/settings.md](docs/settings.md) |
| `core/` | The program. How it works: [docs/architecture.md](docs/architecture.md) |
| `bench/` | Benchmarks with `budgets.json`, the soak test, and `searches.tsv` (what is typed and what must come first) |
| `docs/windows-facts.md` | What Windows does not document and we found out by measuring. Read it before you fight Windows |

In an installed Tileshell there is only `shell/`, `docs/` and `prompts/` beside the program. That is enough for everything but `core/`.

For a personal look or screenshot match, follow [prompts/appearance.md](prompts/appearance.md). Edit only the relevant lines in
`%APPDATA%/Tileshell/appearance.ini` (last layer after personal Lua); **never rebuild**. Reference: [Appearance](docs/settings.md#appearance).
`./tileshell.exe widget appearance --press Bar` draws the editor without persisting its edits.

## First decide where a change belongs

1. **Only for the person you work for** (their apps, their keys, their servers): `%APPDATA%/Tileshell/`. Never `shell/`.
2. **A widget, a command, a look, for everybody:** `shell/`. Never needs a change in `core/`.
3. **New live data, a new element, a bug:** `core/`.

A pull request that contains somebody's name, paths, addresses or taste is in the wrong place.

## Commands

```powershell
pwsh check.ps1                    # everything a commit has to pass: format, lints, build, tests, widgets, searches
pwsh check.ps1 -Quick             # format, lints and tests only
cargo test -p tileshell desk       # one part
./tileshell.exe widget quick       # draws one widget and its panel to shots/quick.png; nothing appears on screen
./tileshell.exe widget quick --press "Sound" --wait 1 --out shots/sound.png
./tileshell.exe check              # runs every widget, with data and without, and says what is wrong
./tileshell.exe config             # the settings in force, shipped and own
./tileshell.exe find <words>       # what search shows
./tileshell.exe state              # what the running shell knows of every monitor and window
```

Without `tileshell.exe`, run `pwsh check.ps1` once. **Look at the picture** after every change to a widget: a view that loads is
not yet one that looks right.

## Rules

**The desktop is somebody's.** Whoever you work for is probably using this PC.
- Never run `tileshell live`, `check.ps1 -Desktop`, `bench windows`, `bench soak` or `bench game` unless you were asked to: they take over the screen,
  the keyboard and the mouse. Everything above is safe; `cargo test` opens its windows on a desktop nobody sees.
- `--press` runs handlers for real. Do not press what deletes, sends, or changes the PC. `TILESHELL_DISPLAYS=1` makes changes to
  monitors pretended ones.
- If the shell is running and you are to replace it: `./tileshell.exe send quit`, then start `tileshellw.exe live`, and not while a
  game is in front. `./tileshell.exe restore` gives everything back to Windows, whatever happened.

**The main thread answers the user.** Nothing on it may take longer than one frame at 240 Hz, 4 ms. Slow calls to Windows go to `hands.rs`,
heavy work to the helper process, and `hub::assume` shows the outcome at once.

**Idle costs nothing.** No polling where Windows can tell. No graphics device in this process: creating one alone costs 50 MB.

**Nothing is loaded into another process**, above all not into Explorer.

**One place knows.** Where a window belongs, what is in view and who has the keyboard is written down in `desk.rs` alone. Never keep
any of it a second time, and never let a timer decide it.

**Budgets are held.** `bench/budgets.json` is raised only by a maintainer. Unsafe code and Windows calls stay in the module that
owns them.

**Words.** Comments, texts and errors are short and in plain English, and say why, not what. British spelling in prose (colour,
centre); names in Lua stay as they are (`color`, `center`).

## How things should look

- Colours only from the theme. `accent` or `violet` in one widget, not both; `good`, `warn` and `bad` carry meaning.
- A capsule on the bar says one thing in as few words as possible. Detail belongs in the panel. A widget with nothing to say hides.
- Panels are 296 to 348 wide, titles 17 at weight 600, cards `radius = 20` with `fill = "fill"`. Real data only.
- Say how things look *now*; the shell animates the way there. Give rows of a changing list an `id`.

## How to work on it

1. Make the fault happen first: windows and focus in the tests of `desk.rs` (it knows nothing of Windows, so anything can be
   played), widgets with `tileshell widget`, clicks and keys in `core/tests/`.
2. Repair the cause in the one place that decides, not the symptom where it shows.
3. Changed what search finds? Add the line to `bench/searches.tsv`.
4. Changed something a widget can use? `docs/widgets.md` is checked by a test: a source or action missing there fails the build.
5. `pwsh check.ps1`, then `CHANGELOG.md` when a user would notice.

Say plainly what you could not check. Speed, games, several monitors and a real restart need a person or an idle PC.
