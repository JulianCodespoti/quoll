# Stage 2: widgets

Turn drawing into something people and agents can change without touching the core: a bar on every monitor, each part of it a small script.

## Build

- **An embedded script language** (Lua is 300 KB and starts in under a millisecond). Every file gets an environment of its own, a limit on steps, and errors in one line with file and
  line number.
- **Elements as plain data**: `row`, `column`, `grid`, `text`, `icon`, `ring`, `slider`, `graph`, `image`, `spacer`. A widget has a `view` that returns such a tree
  for *now*. It never says what changed.
- **Layout** in two passes, measure and place, into a flat list of things to draw and places to click. A row shares spare room by `grow` and cuts text
  that does not fit.
- **Sources**: live data that starts when a view first reads it, runs the view again when it changes, and stops when nobody reads it. Clock, processor,
  memory, network, sound, media, battery first. Callbacks where Windows has them.
- **Hot reload**: a saved file is taken over at once; one that does not load leaves the version before in place.
- **A command that draws one widget** and its panel, enlarged, into a picture, with steps such as "press this". This is how an agent sees what it does.
- **Two layers of settings**: the shipped files, and a folder of the user's own laid over them that updates never touch. Do this now; pulling them apart later is a
  week's work.

## What we learnt

- Tables that say how things look beat commands that change things. All movement in stage 3 comes for free from that.
- Give every part a key that stays the same from one run to the next: its own `id`, or its position among those of the same kind.
- A widget that has nothing to say returns nothing, and the bar closes the gap. That keeps a bar calm more than any design does.
- Write the reference while you build, and have a test compare it with the code. Agents believe what is written.

## Done when

- A new agent that has read only your reference writes a working widget at the first attempt. Try it with one that has not seen this conversation.
- With five widgets on two bars the program costs under 1 ms of processor per second.
- A mistake in any file names the place and leaves the bar as it was.
