# Stage 3: panels and movement

A click opens a panel below its widget. Everything that changes glides there, at the full rate of the screen, without a single widget knowing about it.

## Build

- **One comparison** between the scene before and the scene now, by key: what stays glides in place, size, colour and value; what is new fades in; what is gone fades out;
  words that change dissolve; numbers of equal width change at once.
- Movement by time, not by picture: `from`, `to`, when it began, how long, easing out. Interrupted, it goes on from where it is.
- **Panels** that open, turn into one another, grow and shrink. The first picture already shows something. The window covers all of the way while it grows and shrinks
  to fit afterwards.
- **Sliders** that stay under the finger whatever their handler costs: the core moves the slider, and tells the widget whole percentages.
- **Outcome first**: a switch shows its new state in the same moment; the call to Windows happens on another thread. A reading that began before the change
  must not undo it on screen.
- Keys in an open panel: arrows and Tab choose, Enter presses, Escape closes. The mouse is optional.

## What we learnt

- Keep step with the compositor (`DwmFlush`) while something moves, and sleep the moment nothing does.
- 180 to 280 ms with an ease-out feels quick; the same time linear feels slow. Opening may take longer than closing.
- Only the pixels between old and new are drawn again. Letters reach a little outside their box.
- A mouse reports up to 8,000 times a second. Only its last place in each picture counts.

## Done when

- A panel is drawn 3 ms after the click. While it moves, over 95 % of the screen's pictures are new ones, measured.
- A slider dragged quickly for five seconds never leaves the pointer, while its handler sleeps 50 ms each time.
- Clicking as fast as you can for a minute leaves memory where it was.
