# Stage 1: pixels

Draw glass, text and icons, on the processor, into layered windows. Everything later stands on this, so it has to be right and small.

## Build

- **A rasteriser** for premultiplied BGRA: rounded rectangles, gradients, shadows, hairlines, rings, line graphs, pictures. Shapes sit on whole pixels, so the mask of a
  corner is computed once and used again. Continuous corners (a superellipse) look calmer than quarter circles.
- **Text** with DirectWrite for shaping and glyph masks; keep masks and shaped lines, not whole texts. Digits of equal width as an option, for numbers that change.
  Letters are placed at fractions of a pixel; boxes are not.
- **Icons** from path data (Lucide has a free set), stroked at the size they are shown. Keep the masks in use only.
- **Glass**: blur the wallpaper once in the helper process, save it at about 160 × 90, stretch it when drawing, add a tint, a light from above and a hairline.
  Windows' own blur costs graphics memory and shows the wrong thing behind a tiled window; this looks the same and costs nothing.
- **Windows** with an alpha for every pixel (`UpdateLayeredWindow` with the part that changed). `WS_EX_NOACTIVATE` and `WS_EX_TOOLWINDOW` for bars.
- Everything in logical units with a scale, from the first line on. Two monitors may have two scales.

## What we learnt

- Draw only what changed, and hand over only that. A bar of 2560 × 50 redrawn whole for every number is most of your processor time.
- Gradients on dark glass show bands. A trace of noise removes them.
- Large blocks of pixels leave holes in the common heap. Give them pages of their own from the start.
- Look at every picture at 100 % and at 200 %. Most faults in drawing are visible, and invisible to tests.

## Done when

- One picture shows a pane with a title, body text, a row of icons, a ring and a graph, at 100, 125, 150 and 200 %, and I would believe it came from a good
  operating system.
- Drawing it takes under 1 ms, the program holds under 8 MB, and nothing on the graphics card.
