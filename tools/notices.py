"""Writes THIRD_PARTY_NOTICES.md: what is inside tileshell.exe and shell/assets, and under which licence.

    python tools/notices.py        run it when a dependency was added
"""
import json, re, subprocess
from pathlib import Path

ROOT = Path(__file__).parent.parent
HEAD = """# Third-party notices

Tileshell is MIT licensed (see [LICENSE](LICENSE)). It contains the work of others, for which we are grateful.

| What | Where | Licence |
|---|---|---|
| [Inter](https://github.com/rsms/inter), the typeface | `shell/assets/Inter.ttc` | [SIL Open Font License 1.1](shell/assets/Inter-LICENSE.txt) |
| [Lucide](https://lucide.dev), the icons | `shell/assets/icons.tsv` | [ISC, parts MIT](shell/assets/icons-LICENSE.txt) |
| [Unicode](https://www.unicode.org) emoji list and CLDR annotations | `shell/assets/emoji.tsv` | Unicode License v3, below |
| [Lua](https://www.lua.org) 5.4 | in `tileshell.exe` | MIT, below |
| The Rust libraries below | in `tileshell.exe` | as named |

The wallpapers are rendered by `tools/wallpaper.py` and are part of Tileshell.
"""
LUA = """Copyright (C) 1994-2025 Lua.org, PUC-Rio.

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the
following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def run(*args):
    return subprocess.run(args, cwd=ROOT, capture_output=True, text=True, encoding="utf8", check=True).stdout


# Only what ends up in the program: no build tools, no macros.
tree = run("cargo", "tree", "-p", "tileshell", "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}")
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked"))
out, texts = [HEAD], {}
for p in sorted(meta["packages"], key=lambda p: p["name"]):
    if (p["name"], "v" + p["version"]) not in used or p["name"] == "tileshell":
        continue
    folder = Path(p["manifest_path"]).parent
    files = [f for f in folder.iterdir() if re.match(r"(?i)(licen[sc]e|copying)", f.name) and f.is_file()]
    mit = [f for f in files if "mit" in f.name.lower()] or files
    text = mit[0].read_text(encoding="utf8").strip().replace("\r\n", "\n") if mit else ""
    texts.setdefault(text, []).append(f"[{p['name']}]({p['repository']}) {p['version']} ({p['license']})")
out.append("## Lua\n\n```text\n" + LUA + "\n```\n")
for text, names in sorted(texts.items(), key=lambda t: t[1]):
    out.append("## " + ", ".join(n.split("]")[0].strip("[") for n in names) + "\n\n" + "\n".join("- " + n for n in names) + "\n")
    if text:
        out.append("```text\n" + text + "\n```\n")
out.append("## Unicode data\n\n```text\n" + (ROOT / "shell/assets/emoji-LICENSE.txt").read_text(encoding="utf8").strip() + "\n```\n")
(ROOT / "THIRD_PARTY_NOTICES.md").write_text("\n".join(out), encoding="utf8", newline="\n")
print(len(texts), "licence texts")
