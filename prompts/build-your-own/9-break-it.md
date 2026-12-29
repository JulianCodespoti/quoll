# Stage 9: break it

Everything works when you try it. Now find out what happens when somebody uses it.

## Build

- **A soak test on the real desktop**: random actions with real keys, a real mouse and windows of three programs, for hours, while nobody is there. It keeps an account of its own of what
  should be, and after each burst compares: every window's place, monitor and order, what is in view, who has the keyboard by Windows and by the shell, and which window a typed
  key really arrives in. When something is wrong it prints the seed and what the shell did.
- A way to favour one kind of action, which finds rare meetings in minutes instead of days.
- **Reviews by agents that have not seen the code** (`break-it.md`), one after the other, each with the actual program, until several in a row find nothing worth fixing.

## What we learnt

- The test must not ask the shell what is right. An account of its own found what no review had.
- Every fault found by a person goes into the soak test first. If the test could not have seen it, teach it to look there.
- When reviews keep finding faults of one kind, do not repair the tenth. Change what makes them possible. We did it once, with 98 findings on the table, and the kind was gone.
- Reviewers told that they may find nothing are more honest than those who must deliver.
- Long runs find what no scenario does: one freeze of 3.6 seconds in ten thousand actions, because Explorer was busy.

## Done when

- Ten thousand random actions with at most a handful of wrong moments, each understood.
- Three fresh reviewers in a row find nothing that would bother you.
- A real week.
