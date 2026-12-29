# Try to break it

You have not seen this code before, and that is why you are asked. Find what is wrong with Tileshell **<or: with this change / this module>**. Do not
repair anything.

- Read `AGENTS.md` for the rules, then the code against them. Then use it as a person would, in the ways that are safe there: `tileshell widget` with
  every `--press` that changes nothing, `tileshell find` with a hundred things people really type, tests on the hidden desktop.
- Go where two things meet: a monitor goes while a window is dragged; a dialog opens on a workspace nobody sees; a program is killed while its menu is
  open; a very long name; no network; Explorer is busy; two of the same program; a scale of 150 % beside one of 100 %.
- For each finding: how to make it happen, step by step; what happens and what should; the line that causes it, if you know. Only what you have
  seen or can prove from the code. No taste, no style, no "might".
- Order them by how much they would bother somebody who uses this all day. Say what you checked and found to be fine.

"Nothing worth fixing" is a good answer when it is true. We stopped asking for more rounds when four reviewers in a row gave it.
