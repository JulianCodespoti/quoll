# Stage 8: survive

A shell that dies takes the whole desktop with it. Make it one that does not, and that comes back as it was.

## Build

- **A guard**: a tiny second process that waits for the first to end, puts the desktop back, and starts it again unless the end was meant.
- **After a crash** every window is found where it was, by the notes left on the windows.
- **After a restart of the PC** apps come back with their windows on their workspace, in their place and split. The list of what is open is left alone while Windows shuts
  down, when programs close one after the other.
- **Monitors** that sleep, go, come back or change size: windows go to one that is there, and home when theirs returns.
- **Games**: found by what Windows itself has recognised. While one is in front, its keys are its own, nothing is drawn over it, nothing copies it.
- **Files** written so that a power cut leaves the old or the new one, whole.
- A mistake in the user's own settings must not leave them without a shell: fall back to the shipped ones and say so.

## What we learnt

- Installers send the same messages as a shutdown. We were gone after each update of some other program until we told them apart.
- After a monitor returns, Windows moves windows on its own for up to ten seconds, also those not in use.
- Anything handed to Windows as a callback must live as long as Windows may call it. That was our most common crash.
- Settings of the session (focus, snapping) are gone after an unexpected logoff; set them again at each start.

## Done when

- Killed twenty times at random moments with windows open: the desktop is right within two seconds each time.
- A simulated and a real restart bring everything back. The real one needs me: give me a list of what to look at.
- A monitor switched off and on again leaves everything where it was.
