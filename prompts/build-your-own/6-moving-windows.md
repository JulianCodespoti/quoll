# Stage 6: moving windows

Windows glide to their new places without a dropped picture, whatever their programs do.

## Build

- **A stage** over each monitor while something moves: live copies of the wallpaper and the windows (`DwmRegisterThumbnail`), moved by Windows' compositor. The real windows go to
  their new places below, one every other picture. Then the stage goes.
- The same for dragging and sizing by hand, for the coloured edge of the window in use, for tab strips: whatever moves together is part of the same picture.
- The bar and the dock follow in the second picture, so that the first one is out as early as possible.
- **A benchmark with real keys** that watches the pictures Windows really shows (desktop duplication): time to the first change, pictures delivered, longest gap. It stops when
  somebody touches the PC.

## What we learnt

- Never resize real windows step by step. Browsers and editors take 20 to 100 ms per size.
- Register the copies before they are needed, one at a time while nothing moves, and open the stage when the modifier key goes down: a resting compositor is late with its
  first pictures.
- A window that grows shows an empty block until its program has drawn. Show the old picture until then.
- A copy with a chosen part is counted from the corner of the window's unseen frame, 7 px off. Compare a still copy with the real window, pixel by pixel.
- Never copy a full-screen game, not even an unseen one: it loses its direct way to the monitor.
- Compare versions in turns, A B A B, on the same screen. Yesterday's numbers are worth nothing.

## Done when

- Switching, moving and sizing by key: every picture delivered at the rate of the screen, first change within three pictures, longest gap under two and a half.
- A still copy and the real window are identical to the pixel.
- A game beside it loses under 1 % of its pictures and no time from key to screen, measured in turns with and without the shell.
