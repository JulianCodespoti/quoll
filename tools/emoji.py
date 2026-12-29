"""Makes shell/assets/emoji.tsv: every emoji Windows can draw, with its name, its group and other words for it.

    python tools/emoji.py <emoji-test.txt> <annotations.json>

The first comes from unicode.org/Public/emoji/latest, the second from the CLDR's cldr-annotations-full (en).
"""
import json, sys

test, notes = sys.argv[1:3]
notes = json.load(open(notes, encoding="utf8"))["annotations"]["annotations"]
SKIN = {chr(c) for c in range(0x1F3FB, 0x1F400)}
group, rows = "", []
for line in open(test, encoding="utf8"):
    if line.startswith("# group:"):
        group = line.split(":", 1)[1].strip()
    if "; fully-qualified" not in line or group == "Component":
        continue
    rest = line.split("#", 1)[1].strip()
    char, version, name = rest.split(" ", 2)
    # Windows' font is a little behind the standard.
    if SKIN & set(char) or float(version[1:]) > 15.1:
        continue
    n = notes.get(char) or notes.get(char.replace("\ufe0f", "")) or {}
    words = [w for w in n.get("default", []) if w not in name]
    rows.append("\t".join([char, name, group, " ".join(words)]))
open("shell/assets/emoji.tsv", "w", encoding="utf8", newline="\n").write("\n".join(rows) + "\n")
print(len(rows), "emoji")
