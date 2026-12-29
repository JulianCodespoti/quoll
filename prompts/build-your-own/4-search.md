# Stage 4: search

One field for everything that is done more than once. It opens on a tap of the Windows key and answers every letter at once.

## Build

- **Apps** from the Start menu, shortcuts, Store apps, Steam, Epic and the list of installed programs, without doubles. Settings pages from the list Windows ships for its own
  search. Read by the helper, kept in one small file.
- **Files by name**, all of them: the helper reads each drive once; after that only the folders that Windows' change journal names. It needs neither a service nor an
  administrator. Not in memory while search is shut.
- **Commands** from a script file: a title, other words for it, and what it does. What cannot be taken back asks for Enter twice.
- **Answers**: sums, units, money, times in other places, dates.
- **Order**: exact name, beginning of the name, beginnings of words, all letters in order. What is used often rises, but never above an exact match.
- **A list of what is typed and what must come first**, checked by one command.

## What we learnt

- Everything but files answers in the same picture as the key press. Files come a few milliseconds later and must not move what is already there under the finger.
- Ranking is never finished by thinking. Have an agent write down a thousand things you might type in a year and what each should find, **before** it
  looks at the results. Of 1,089, ours got 210 wrong; most lacked a word nobody had written down.
- What must *not* come first matters as much: "re" must not offer Restart, "close" not "Close everything".
- Typing goes on while a list is redrawn. Test with real key messages, quickly.

## Done when

- Key press to new results: under 3.5 ms for 95 of 100. Files in under 40 ms with a million of them.
- The list has 200 lines or more and passes.
- I have used only this to open things for a day.
