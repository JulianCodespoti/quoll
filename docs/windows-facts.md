# What Windows does not tell you

Found by measuring while building Tileshell, mostly on Windows 11 build 26200. None of it is promised by Microsoft, so check it again
before relying on it; the module named has the code. If you build anything that manages windows on Windows, this page may save you weeks.

## Windows of other programs

- **What the eye sees is not `GetWindowRect`.** There is an unseen edge of about 7 px for sizing. `DWMWA_EXTENDED_FRAME_BOUNDS` is what the
  eye sees, and the difference has to be added when placing (`wnd.rs`).
- **Hiding without being noticed is called cloaking.** For windows of others only the desktop may do it: `IApplicationView::SetCloak`, reached
  through the immersive shell's service provider. The interface is not documented. `ShowWindow(SW_HIDE)` is noticed by programs, and some
  never come back properly (`Views` in `wnd.rs`).
- **Asking how small a window may become can hang you.** `WM_GETMINMAXINFO` is answered by the program. Ask from another thread and with a time limit.
- **Settings and other Store apps live in a frame that Windows lends them** (`ApplicationFrameHost.exe`). At first there is only the frame with a
  title, and the program behind it is known a moment later.
- **Windows of administrators cannot be moved or read**, and your keyboard hook hears nothing while one has the focus.
  If you run as administrator yourself, three things change: what you start is administrator too, unless you lend it the rights of the desktop's own
  process (`CreateProcessWithTokenW`, `rights.rs`); messages of ordinary programs no longer reach you until you let each through
  (`ChangeWindowMessageFilterEx`); and a task that is to live on needs a time limit of zero and priority 4, or it is slow and ends after three days.

## The keyboard

- **`SetForegroundWindow` works only for whoever had the last input.** Sending a meaningless key first makes you that one (`keys::nudge`).
- **Win or Alt released with nothing pressed in between opens the Start menu or a menu bar.** Slip in the unassigned key `0xE8` (`keys::mask`).
- **When a window closes, Windows puts another in front, and not the one you want.** That comes as the same notice as a click of the user, so
  telling "the user", "the program" and "Windows filling a gap" apart is the hardest part of a window manager (`Keyboard::judge` in `desk.rs`).
- **Focus that follows the mouse exists already** (`SPI_SETACTIVEWINDOWTRACKING`) and costs nothing. But then whatever comes to lie under a resting
  pointer gets the keyboard, and closing a window with a key takes the pointer to the middle of the next one. Leave it on only while a hand
  moves the mouse.
- **A keyboard hook on a busy thread delays all typing**, and Windows throws it out in the end. Give it a thread of its own that does nothing else.

## Movement

- **Resizing real windows in every frame is never smooth**, for every program has to draw again. Move live copies (`DwmRegisterThumbnail`) and
  resize the real ones behind them.
- **A copy with a chosen part is counted from the corner of the unseen frame**, 7 px off from one without.
- **A resting compositor needs a few frames to wake.** Open what will move before it moves, when the modifier key goes down.
- **Resizing several windows in one frame costs the compositor up to 20 ms.** One every other frame does not show.
- **A copy keeps a full-screen game from going straight to the monitor.** Never register one of a game.
- **Creating a Direct3D device costs 50 MB**, before anything is drawn.

## Monitors

- **`SetDisplayConfig` takes a refresh rate only together with a scan line order.** Leave that unspecified and all you get is error 87.
- **One that stays as it is has to keep its old target mode in the list**, or it goes dark for a moment too.
- **The size of a turned monitor** is named before the turn by some drivers and after it by others. `EnumDisplaySettings` is certain.
- **Scale can be read and set at once**, by the undocumented device info types −3 and −4, in steps from what Windows advises. HDR is type 16
  on new versions and 10 before; the brightness of white in HDR is −18 (`displays.rs`).
- **When a monitor goes or comes back, Windows puts windows where it remembers them from**, for up to ten seconds after your own work is
  done. Listen to every window for that time, not only the one in use.
- **Windows keeps the wallpaper of each monitor under a number.** After one was disconnected that number can be higher than Windows reads at the next
  start, and it shows an old picture (`wnd::mend_wallpapers`).

## The taskbar's work

- **Tray icons go to the first window named `Shell_TrayWnd`.** Explorer puts its own in front again now and then; look every second.
- **Hand things on to Explorer with a time limit.** It is busy for seconds at times, and a plain `SendMessage` stops you for as long.
- **Explorer shows a hidden taskbar again** when a window asks for attention. Hiding it once more only brings it back once more; making it perfectly
  clear works.
- **Notifications can be read** with `UserNotificationListener`, and Windows' banners kept away with the settings interface of its quiet hours.
- **During a drag nobody hears of the mouse but its source.** A window of class `CLIPBRDWNDCLASS` taking the mouse is how you learn that one has begun.

## Shutting down

- **An installer sends the same messages as a shutdown**, with `ENDSESSION_CLOSEAPP`. Do not take it for one.
- **Whoever wants to know what was open must be told before the others close**: `SetProcessShutdownParameters` with a high level.
- **With fast start-up the clock since boot goes on counting.** The logon's authentication id tells one session from the next.

## Files, memory, trust

- **The change journal can be read without being administrator** (`FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`), so a file index needs neither a service nor
  rights. It names no files, but the folders in which something changed, which is enough.
- **The common heap does not give back what it held** for pictures that lived for a moment. Large blocks want pages of their own.
- **Games Windows has recognised** are listed under `HKCU\System\GameConfigStore\Children`.
- **Defender guesses.** A small unsigned program with a keyboard hook looks like malware to it, and a fresh build may be taken away.
