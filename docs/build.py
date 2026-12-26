"""Build the documentation: python docs/build.py

The pages in docs/pages are written by hand. This adds the rest, so that it
cannot fall behind the engine:

- a scene in a page (a ```json block with "schema") is checked, and its
  picture or video is made and shown above it;
- the reference is written from `sifr types`, the commands' own help and the
  scene format in AGENTS.md;
- the gallery shows the scenes in examples/.

Needs the packages in docs/requirements.txt, FFmpeg, and a `sifr` built with
`cargo build --release -p sifr-cli`. The site is written to target/docs/site.
"""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import hashlib
import html
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from urllib.parse import unquote

HERE = Path(__file__).resolve().parent
REPO = "https://github.com/Amiro17/sifr-engine"
FENCE = re.compile(r"^```(\w*)[^\n]*\n(.*?)^```[ \t]*$", re.S | re.M)
# The reference's pages from AGENTS.md: heading there, file, title, opening.
FORMAT = [
    ("Document format", "scene-file", "The scene file", "What a scene file holds, and the rules its parts follow."),
    ("Layout rules of thumb", "layout", "Layout", "Sizes and places that read well on screen."),
    ("Node types", "objects-in-depth", "Objects in depth",
     "How each kind of object behaves. For every property and its default, see [All objects](objects/index.md)."),
    ("Text", "text", "Text and lists", "Fonts, wrapping, markup and scripts."),
    ("Formulas (`math` nodes)", "formulas", "Formulas", "The TeX that a `math` object takes."),
    ("Files", "files", "Pictures and font files", "Images, SVG files and fonts from your own folder."),
    ("Groups and copies", "groups", "Groups and copies", "Moving things together, bending space and repeating an object."),
    ("3D", "3d", "3D", "Views, solids, surfaces and planes in space."),
    ("Expressions", "expressions", "Expressions", "The small language that ties values together."),
    ("Clips and timing", "clips", "Clips and timing", "Everything that can happen in a step, and when."),
    ("Operations (for `sifr apply` and `window.sifr.apply`)", "operations", "Edit operations",
     "Changes to a scene as data, for `sifr apply` and the editor's `window.sifr.apply`."),
    ("Problem codes", "problems", "Problem codes", "The stable codes that errors carry."),
]

# These are lists of topics. In the others the lists explain a paragraph.
ADDED = {"more", "frame", "specs", "create", "exit", "tween", "morph", "indicate"}  # headings sections() makes
SECTIONED = {"scene-file", "objects-in-depth", "clips", "3d", "groups", "files"}
VALUES = [
    ("number", "`1.5`", "One number."),
    ("vec2", "`[2, 1]`", "A point, a size or a range: two numbers."),
    ("vec3", "`[2, 1, 0]`", "A point in space, or three angles."),
    ("vec4", "`[1, 0, 0, 1]`", "A 2×2 matrix, row by row."),
    ("vec9", "`[1, 0, 0, 0, 1, 0, 0, 0, 1]`", "A 3×3 matrix, row by row."),
    ("numbers", "`[3, 5, 4]`", "A list of numbers."),
    ("points", "`[0, 0, 2, 0, 1, 1]`", "Points one after another, here three of them."),
    ("bool", "`true`", "`true` or `false`."),
    ("color", "`\"#58c4dd\"`", "`#rgb`, `#rrggbb`, `#rrggbbaa` or a name such as `red`."),
    ("text", "`\"Hello\"`", "Plain text."),
    ("label", "`\"Hello\"`", "Text to show."),
    ("code", "`\"x = 1\"`", "A program's text."),
    ("tex", "`\"x^2\"`", "A formula in [TeX](../formulas.md)."),
    ("table", "`\"a & b\"`", "TeX cells: `&` between cells, `\\\\` between rows."),
    ("fn(x)", "`{ \"expr\": \"x^2\" }`", "A function, written as an expression in the variables it names."),
]


class Stop(Exception):
    pass


class Builder:
    def __init__(self, root: Path, out: Path, sifr: Path):
        self.root, self.out, self.sifr = root, out, sifr
        self.pages = out / "pages"
        self.media = self.pages / "media"
        self.cache = out / "cache"
        self.jobs: dict[str, tuple[Path, str]] = {}
        self.lint: set[str] = set()  # what the pages teach is laid out well
        self.version = hashlib.sha256(sifr.read_bytes()).hexdigest()

    def run(self, *args, cwd: Path | None = None) -> str:
        done = subprocess.run([self.sifr, *map(str, args)], cwd=cwd or self.root, capture_output=True, encoding="utf-8")
        if done.returncode:
            raise Stop(f"sifr {' '.join(map(str, args))}\n{done.stdout}{done.stderr}")
        return done.stdout

    # ------------------------------------------------- pictures and videos

    def show(self, scene: Path, size: str = "960x540", still: str | None = None) -> tuple[str, bool]:
        """Queue a scene's picture or video. Its name, and whether it moves."""
        doc = json.loads(scene.read_text(encoding="utf-8"))
        w, h = map(int, size.split("x"))
        if doc.get("aspect"):
            a, b = doc["aspect"]
            w = h * a // b // 2 * 2
        size = f"{w}x{h}"
        moves = any(b.get("clips") for b in doc.get("beats", []))
        key = hashlib.sha256(b"\0".join([self.version.encode(), scene.read_bytes(), size.encode(),
                                         str(still).encode()])).hexdigest()[:16]
        self.jobs[key] = (scene, size if not still else f"{size}@{still}")
        return key, moves

    def make(self, key: str) -> None:
        scene, spec = self.jobs[key]
        size, _, still = spec.partition("@")
        poster, video = self.cache / f"{key}.png", self.cache / f"{key}.mp4"
        doc = json.loads(scene.read_text(encoding="utf-8"))
        moves = any(b.get("clips") for b in doc.get("beats", []))
        self.run("check", scene)
        if key in self.lint:
            self.run("lint", scene)
        if not poster.is_file():
            self.run("render", scene, "-s", size, "-f", still or self.best(doc), "-o", poster)
        if moves and not video.is_file():
            part = video.with_name(f"part-{key}.mp4")
            self.run("export", scene, "-s", size, "--no-audio", "--threads", "2", "--progress", "none",
                     "--crf", "24", "-o", part)
            part.replace(video)
        for made in (poster, video):
            if made.is_file():
                shutil.copyfile(made, self.media / made.name)

    @staticmethod
    def best(doc: dict) -> str:
        """The frame that stands for a scene before it plays: its end, or
        the start of its last step if that step takes things away."""
        beats = doc.get("beats", [])
        if not any(b.get("clips") for b in beats):
            return "0"
        leaves = any(c["type"] == "exit" for c in beats[-1].get("clips", []))
        return beats[-1]["id"] if leaves and len(beats) > 1 else "end"

    @staticmethod
    def figure(key: str, moves: bool, up: str, label: str) -> str:
        label = html.escape(label, quote=True)
        if moves:
            return (f'<video class="scene" src="{up}media/{key}.mp4" poster="{up}media/{key}.png" '
                    f'aria-label="{label}" muted loop playsinline controls preload="none"></video>')
        return f'<img class="scene" src="{up}media/{key}.png" alt="{label}" loading="lazy">'

    # ------------------------------------------------------ written pages

    def page(self, path: Path) -> None:
        """Copy a page, with every scene in it checked and shown."""
        name = path.relative_to(HERE / "pages")
        text = path.read_text(encoding="utf-8")
        up = "../" * (len(name.parts) - 1)
        count = 0

        def scene(match: re.Match) -> str:
            nonlocal count
            language, body = match.group(1), match.group(2)
            if language != "json":
                return match.group(0)
            try:
                doc = json.loads(body)
            except ValueError as e:
                raise Stop(f"{name}: a json block does not parse: {e}\n{body[:200]}") from e
            if not (isinstance(doc, dict) and "schema" in doc):
                return match.group(0)
            count += 1
            stem = "-".join(name.with_suffix("").parts)
            file = self.out / "scenes" / f"{stem}-{count}.json"
            file.write_text(body, encoding="utf-8")
            title = re.search(r"^# (.+)$", text, re.M)
            key, moves = self.show(file)
            self.lint.add(key)
            label = doc.get("description") or f"{title.group(1) if title else stem}, example {count}"
            return f"{self.figure(key, moves, up, label)}\n\n{match.group(0)}"

        target = self.pages / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(FENCE.sub(scene, text), encoding="utf-8", newline="\n")

    # -------------------------------------------------- the scene format

    @staticmethod
    def blocks(text: str) -> list[str]:
        """Paragraphs, list items with all they hold, and code, in order. A
        paragraph that ends in a colon keeps the list or code after it."""
        out, fenced = [], False
        for line in text.strip("\n").split("\n"):
            starts = not fenced and (line.startswith("- ") or
                                     (line and not line.startswith(" ") and (not out or out[-1].endswith("\n"))))
            if line.startswith("```"):
                fenced = not fenced
            if starts:
                out.append(line)
            else:
                out[-1] += "\n" + line
        joined: list[str] = []
        for block in out:
            led = joined and not joined[-1].startswith("- ") and joined[-1].split("\n\n")[0].rstrip().endswith(":")
            if led and block.startswith(("- ", "```")):
                joined[-1] += "\n" + block
            else:
                joined.append(block)
        return joined

    @staticmethod
    def deeper(text: str) -> str:
        """Lists nest by two spaces in AGENTS.md and by four in the site,
        which also wants an empty line between a paragraph and its list."""
        out, fenced, item = [], False, False
        for line in text.split("\n"):
            indent = len(line) - len(line.lstrip(" "))
            if not fenced and out and out[-1] and line.startswith("- ") and not item:
                out.append("")
            if not line or line.lstrip().startswith("- "):
                item = bool(line)
            elif not line.startswith(" "):
                item = False
            out.append(" " * indent + line)
            if line.lstrip().startswith("```"):
                fenced = not fenced
        return "\n".join(out)

    @classmethod
    def sections(cls, text: str, level: int = 2) -> str:
        """Items with a bold title become sections, so a page has contents
        and links. What has no title comes first, or last if it came late."""
        first, titled, last = [], [], []
        for block in cls.blocks(text):
            body = block
            if block.startswith("- "):
                body = "\n".join(line[2:] if line[:2] in ("- ", "  ") else line for line in block.split("\n"))
            title = re.match(r"\*\*([^*]+?):\*\*\s*|(Clip types|Eases):\n|(Frame specs) (?=accepted)", body)
            if level == 3 and not title:
                title = re.match(r"(`)(\w+) \{", body)
            if not title:
                (last if titled else first).append(cls.deeper(block))
                continue
            clip = title[1] == "`"
            name = f"`{title[2]}`" if clip else next(g for g in title.groups() if g)
            rest = body if clip or title.lastindex == 3 else body[title.end():]
            if rest and not rest.startswith(("`", "- ")):
                rest = rest[0].upper() + rest[1:]
            inner = cls.sections(rest, 3) if name == "Clip types" else cls.deeper(rest)
            titled.append(f"{'#' * level} {name[0].upper() + name[1:]}\n\n{inner.strip()}")
        parts = ["\n".join(first), *titled]
        if last:
            parts.append((f"{'#' * level} More\n\n" if titled else "") + "\n".join(last))
        return "\n\n".join(p.strip("\n") for p in parts if p)

    def format(self) -> None:
        guide = (self.root / "AGENTS.md").read_text(encoding="utf-8")
        body = guide.split("\n## Document format\n", 1)[1].split("\n## Working on the code\n", 1)[0]
        parts = {"Document format": body.split("\n### ", 1)[0]}
        for part in body.split("\n### ")[1:]:
            heading, _, rest = part.partition("\n")
            parts[heading.strip()] = rest
        if set(parts) != {heading for heading, *_ in FORMAT}:
            raise Stop(f"the scene format's headings changed: {set(parts) ^ {h for h, *_ in FORMAT}}")
        for heading, file, title, opening in FORMAT:
            text = self.sections(parts[heading]) if file in SECTIONED else self.deeper(parts[heading].strip("\n"))
            # Moving things about must not lose or add a word.
            before, after = (Counter(re.findall(r"\w+", s.lower())) for s in (parts[heading], text))
            if before - after or set(after - before) - ADDED:
                raise Stop(f"{file}.md does not hold the words of `{heading}`: {before - after} {after - before}")
            # "See 3D below" is another page here.
            for other, page, *_ in FORMAT:
                word = re.escape(other.split(" (")[0].split(" and ")[0] if other.startswith("Groups") else other.split(" (")[0])
                text = re.sub(rf"\bsee ({word})( below)?(?=[\s,;:.)])", rf"see [\1]({page}.md)", text)
            text = re.sub(r"\bsee (Voiceover)\b", r"see [\1](../guide/voice.md)", text)
            text = text.replace("see the editor above", "see [the editor](../guide/editor.md)")
            (self.pages / "reference" / f"{file}.md").write_text(
                f"# {title}\n\n{opening}\n\n{text}\n", encoding="utf-8", newline="\n")

    # ------------------------------------------------------- the objects

    def objects(self) -> int:
        types = json.loads(self.run("types", "--figures", self.media / "types", "--json"))
        catalogue = json.loads((self.root / "crates/sifr-core/src/catalogue.json").read_text(encoding="utf-8"))
        starters = {t["type"]: t for t in catalogue["types"]}
        if {t["name"] for t in types} != set(starters):
            raise Stop("a type is missing from the catalogue")
        # What most drawn types share is explained once, on its own page.
        drawn = [t for t in types if t["drawn"]]
        common = {}
        for name in ("opacity", "group", "repeat", "rotate", "scale", "attach", "offset", "dash", "view", "axes"):
            # In 3D some of these names mean something else: count one meaning.
            uses = [p for t in drawn for p in t["props"] if p["name"] == name]
            told = Counter((p["type"], p["help"] if name in ("rotate", "scale") else "") for p in uses)
            (kind, words), count = told.most_common(1)[0]
            common[name] = (dict(next(p for p in uses if p["type"] == kind and words in p["help"])), count)
        common["axes"][0]["help"] = "If set, positions are in these axes' coordinates instead of scene units."
        shared = {"opacity", "group", "repeat"}
        folder = self.pages / "reference/objects"
        folder.mkdir(parents=True, exist_ok=True)

        index = ["# All objects", "",
                 f"A scene is made of objects, called nodes in the file. Sifr has {len(types)} types. "
                 "Pick one to see what it takes.", ""]
        for category in catalogue["categories"]:
            mine = [t for t in types if t["category"] == category["id"]]
            mine.sort(key=lambda t: list(starters).index(t["name"]))
            index += [f"## {category['title']}", "", '<div class="tiles">']
            page = [f"# {category['title']}", ""]
            for t in mine:
                href = f"{category['id']}.md#{t['name'].lower()}"
                title, name = html.escape(t["title"]), t["name"]
                index.append(f'<a class="tile" href="{href}"><img src="../../media/types/{name}.svg" alt="" loading="lazy">'
                             f"<b>{title}</b><code>{name}</code></a>")
                page += self.object(t, starters[name], shared)
            index += ["</div>", ""]
            (folder / f"{category['id']}.md").write_text("\n".join(page), encoding="utf-8", newline="\n")
        (folder / "index.md").write_text("\n".join(index), encoding="utf-8", newline="\n")

        rows = ["# Properties many objects share", "",
                "These mean the same wherever they appear, so the pages of the objects do not repeat all of them.", "",
                *self.table([p for p, _ in common.values()], {n: c for n, (_, c) in common.items()}), "",
                "## What the values look like", "",
                "| Takes | Write | Meaning |", "| --- | --- | --- |",
                *(f"| `{kind}` | {write} | {meaning} |" for kind, write, meaning in VALUES), "",
                "A number, a point or a list of numbers can also be an expression: `{ \"expr\": \"a + 1\" }`. "
                "[Expressions](../expressions.md) says how.", ""]
        kinds = {p["type"] for t in types for p in t["props"] if not p.get("options")}
        unknown = {k for k in kinds if not k.startswith(("ref", "fn"))} - {kind for kind, *_ in VALUES}
        if unknown:
            raise Stop(f"docs/build.py does not explain these values yet: {sorted(unknown)}")
        (folder / "shared.md").write_text("\n".join(rows), encoding="utf-8", newline="\n")
        return len(types)

    def object(self, t: dict, starter: dict, shared: set[str]) -> list[str]:
        name = t["name"]

        def named(value, expression=False):
            """The catalogue calls the type's own node "it": give it a name."""
            if isinstance(value, dict):
                return {k: named(v, k == "expr") for k, v in value.items()}
            if isinstance(value, list):
                return [named(v) for v in value]
            if expression:
                return re.sub(r"\bit(?=\.)", f"{name}1", value)
            return f"{name}1" if value == "it" else value
        nodes = named(starter["nodes"])
        lines = ",\n".join(self.node(n) for n in nodes)
        file = self.out / "scenes" / f"type-{name}.json"
        file.write_text('{"schema": 1, "fps": 60, "nodes": [' + lines + "]}", encoding="utf-8")
        try:
            self.run("check", file)
        except Stop as problem:
            # A type that draws a file names one the reader has yet to bring.
            if "[asset]" not in str(problem) or not any(p.get("files") for p in t["props"]):
                raise
        facts = []
        if t.get("handles"):
            facts.append("In the editor you can drag its " + ", ".join(f"`{h}`" for h in t["handles"]) + ".")
        if t.get("family"):
            others = {"path": "any other outline, such as a circle, a line or a graph",
                      "glyphs": "another formula or text"}[t["family"]]
            facts.append(f"A [`morph` clip](../clips.md) can turn it into {others}.")
        props = [p for p in t["props"] if p["name"] not in shared]
        out = [f"## {t['title']} {{ #{name.lower()} }}", "", f"`\"type\": \"{name}\"`", "",
               f'<img class="figure" src="../../media/types/{name}.svg" alt="{html.escape(t["title"], quote=True)}" loading="lazy">',
               "", self.prose(t["help"]), "", "```json", '"nodes": [', lines, "]", "```", "", *self.table(props)]
        if t.get("computed"):
            out += ["", "It also gives these functions to expressions:", ""]
            out += [f"- `{name}1.{c['type']}`: {self.prose(c['help'])}" for c in t["computed"]]
        others = [f"`{n}`" for n in sorted(shared) if any(p["name"] == n for p in t["props"])]
        if others:
            facts.append(f"It also takes {', '.join(others)}, which [work the same everywhere](shared.md).")
        return [*out, "", " ".join(facts), ""]

    @staticmethod
    def prose(text: str) -> str:
        """Help text is plain: keep Markdown from reading marks into it."""
        parts = re.split(r"(`[^`]*`)", text)
        return "".join(p if p.startswith("`") else re.sub(r"([*_<\[\]\\])", r"\\\1", p) for p in parts)

    def table(self, props: list[dict], counts: dict | None = None) -> list[str]:
        rows = ["| Property | Takes | Default | What it does |", "| --- | --- | --- | --- |"]
        for p in props:
            takes = " or ".join(f"`{o}`" for o in p["options"]) if p.get("options") else self.takes(p["type"])
            if p.get("required"):
                default = "**required**"
            elif p.get("default") is None:
                default = "none"
            else:
                default = f"`{self.value(p['default'])}`"
            what = self.prose(p["help"])
            if counts:
                what += f" ({counts[p['name']]} types)"
            rows.append("| " + " | ".join(c.replace("|", "\\|").replace("\n", " ")
                                          for c in (f"`{p['name']}`", takes, default, what)) + " |")
        fixed = [f"`{p['name']}`" for p in props if not p["animatable"]]
        if fixed and not counts:
            rows += ["", "None of these can be animated." if len(fixed) == len(props)
                     else f"A `tween` can animate all of these except {', '.join(fixed)}."]
        return rows

    @staticmethod
    def takes(kind: str) -> str:
        """`ref<axes|numberLine>` in words: the id of one of these."""
        if kind.startswith("ref"):
            of = re.findall(r"\w+", kind)[1:]
            return "the id of " + ("another object" if not of else " or ".join(f"`{o}`" for o in of))
        return f"`{kind}`"

    @staticmethod
    def value(value) -> str:
        """A default as a person writes it: 1 and 6.2832, not 1.0."""
        def short(v):
            if isinstance(v, list):
                return [short(x) for x in v]
            if isinstance(v, float):
                return int(v) if v.is_integer() else round(v, 4)
            return v
        return json.dumps(short(value), ensure_ascii=False)

    @staticmethod
    def node(node: dict) -> str:
        """A node on one line, or its properties one to a line."""
        def pairs(d):
            return [f'"{k}": {Builder.value(v)}' for k, v in d.items()]
        head = ", ".join(pairs({k: v for k, v in node.items() if k != "props"}))
        props = pairs(node.get("props", {}))
        line = f'  {{ {head}, "props": {{ {", ".join(props)} }} }}'.replace("{  }", "{}")
        if len(line) <= 84:
            return line
        return f'  {{ {head}, "props": {{\n    ' + ",\n    ".join(props) + "\n  } }"

    # ------------------------------------------------------ the commands

    def commands(self) -> int:
        listing = self.run("--help")
        block = listing.split("Commands:\n", 1)[1].split("\n\n", 1)[0]
        commands = [(m[1], m[2]) for m in re.finditer(r"^  ([a-z-]+) +(.+)$", block, re.M) if m[1] != "help"]
        page = ["# Commands", "",
                "Every command prints its own help with `--help`. This page is that help, so it always matches the program.", "",
                "| Command | What it does |", "| --- | --- |",
                *(f"| [`sifr {c}`](#{c}) | {self.prose(about)} |" for c, about in commands), "",
                "Add `--json` to any command for output that a program can read. A command ends with 0 when it worked, "
                "1 when the scene is at fault, and 2 for a mistake in the command or a missing file.", "",
                "## Naming a frame", "", "Wherever a command takes a frame, all of these work:", "",
                "| Write | For |", "| --- | --- |", "| `130` | frame 130 |", "| `2.5s` | two and a half seconds in |",
                "| `b2` | the start of the step `b2` |", "| `b2+30` | 30 frames into it |",
                "| `b2@0.5` | halfway through it |", "| `end` | the last frame |", ""]
        for command, _ in commands:
            text = self.run(command, "--help").replace("sifr.exe", "sifr").strip()
            page += [f"## sifr {command} {{ #{command} }}", "", "```text", text, "```", ""]
        (self.pages / "reference/commands.md").write_text("\n".join(page), encoding="utf-8", newline="\n")
        return len(commands)

    # ------------------------------------------------------- the gallery

    def gallery(self) -> int:
        listed = json.loads((HERE / "gallery.json").read_text(encoding="utf-8"))
        named = [entry["scene"] for group in listed for entry in group["scenes"]]
        found = {p.relative_to(self.root / "examples").with_suffix("").as_posix()
                 for p in (self.root / "examples").rglob("*.json")}
        if set(named) != found or len(named) != len(set(named)):
            raise Stop(f"docs/gallery.json and examples/ differ: {sorted(set(named) ^ found)}")
        page = ["# Gallery", "",
                "Every video here is made by Sifr from one JSON file. Point at a picture to play it, or tap it. "
                "Its name leads to the scene, which you can read, change and export yourself.", ""]
        for group in listed:
            page += [f"## {group['title']}", "", '<div class="cards">']
            for entry in group["scenes"]:
                scene = self.root / "examples" / f"{entry['scene']}.json"
                key, moves = self.show(scene, "640x360", entry.get("still"))
                page.append(f'<figure>{self.figure(key, moves, "", entry["title"])}'
                            f'<figcaption><a href="{REPO}/blob/main/examples/{entry["scene"]}.json">'
                            f'{html.escape(entry["title"])}</a><span>{html.escape(entry["shows"])}</span></figcaption></figure>')
            page += ["</div>", ""]
        (self.pages / "gallery.md").write_text("\n".join(page), encoding="utf-8", newline="\n")
        return len(named)

    # ---------------------------------------------------------- it all

    def commands_exist(self) -> None:
        """Every `sifr ...` a page shows is a command, with options it has."""
        help_of: dict[str, str] = {}
        for path in sorted((HERE / "pages").rglob("*.md")):
            for block in FENCE.finditer(path.read_text(encoding="utf-8")):
                if block.group(1) not in ("sh", "powershell"):
                    continue
                for line in block.group(2).splitlines():
                    line = re.sub(r"^cargo sifr", "sifr", line.strip())
                    if not re.match(r"sifr( |$)", line):
                        continue
                    line = line.split(" #")[0]
                    words = line.split()
                    command = words[1] if len(words) > 1 and not words[1].startswith("-") else ""
                    if command not in help_of:
                        help_of[command] = self.run(*([command] if command else []), "--help")
                    for option in re.findall(r"(?<= )--?[a-z][a-z-]*", re.sub(r"'[^']*'", "", line)):
                        if not re.search(rf"(?<![\w-]){re.escape(option)}(?![\w-])", help_of[command]):
                            raise Stop(f"{path.name}: `{line}`: sifr {command} has no {option}")

    def tools_exist(self) -> None:
        """The MCP tools the AI guide lists are the ones the server has."""
        ask = [{"id": 1, "method": "initialize", "params": {
                    "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "docs", "version": "1"}}},
               {"method": "notifications/initialized"}, {"id": 2, "method": "tools/list"}]
        told = subprocess.run([self.sifr, "mcp", "--root", self.out], text=True, encoding="utf-8", capture_output=True,
                              input="".join(json.dumps({"jsonrpc": "2.0", **a}) + "\n" for a in ask), timeout=60)
        real = {t["name"] for line in told.stdout.splitlines()
                for t in json.loads(line).get("result", {}).get("tools", [])}
        page = (HERE / "pages/guide/ai.md").read_text(encoding="utf-8").split("| Tools | For |", 1)[1].split("\n\n", 1)[0]
        listed = {n for row in page.splitlines() for n in re.findall(r"`(\w+)`", row.split("|")[1] if "|" in row else "")}
        if listed != real:
            raise Stop(f"guide/ai.md lists other MCP tools than sifr has: {sorted(listed ^ real)}")

    def links(self) -> None:
        """Every link, picture and video inside the site leads somewhere."""
        site = self.out / "site"
        pages = {p: p.read_text(encoding="utf-8") for p in site.rglob("*.html")}
        ids = {p: set(re.findall(r'\sid="?([^"\s>]+)', text)) for p, text in pages.items()}
        broken = set()
        for page, text in pages.items():
            if page.name == "404.html":
                continue
            for link in re.findall(r'\s(?:href|src|poster)="?([^"\s>]+)', text):
                link = html.unescape(link)
                if re.match(r"[a-z]+:|//", link):
                    continue
                path, _, anchor = unquote(link).partition("#")
                target = (page.parent / path).resolve() if path else page
                if target.is_dir():
                    target /= "index.html"
                if not target.is_file() or (anchor and target in ids and anchor not in ids[target]):
                    broken.add(f"{page.relative_to(site).as_posix()}: {link}")
        if broken:
            raise Stop("broken links:\n  " + "\n  ".join(sorted(broken)))

    def build(self) -> None:
        if self.out.exists():
            for stale in ("pages", "scenes", "site"):
                shutil.rmtree(self.out / stale, ignore_errors=True)
        for folder in (self.media, self.cache, self.out / "scenes", self.pages / "reference"):
            folder.mkdir(parents=True, exist_ok=True)
        self.commands_exist()
        self.tools_exist()
        for path in sorted((HERE / "pages").rglob("*")):
            if path.suffix == ".md":
                self.page(path)
            elif path.is_file():
                target = self.pages / path.relative_to(HERE / "pages")
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, target)
        for name in ("docs/sifr-dark.svg", "docs/favicon.svg", "docs/editor.png",
                     "crates/sifr-core/fonts/lmroman10-italic.otf"):
            shutil.copyfile(self.root / name, self.pages / "assets" / Path(name).name)
        self.format()
        types, commands, scenes = self.objects(), self.commands(), self.gallery()
        with ThreadPoolExecutor(max(1, (os.cpu_count() or 4) // 2)) as pool:
            list(pool.map(self.make, self.jobs))
        # For AI agents: the whole authoring guide in one file.
        shutil.copyfile(self.root / "AGENTS.md", self.pages / "llms-full.txt")
        # The one-line installers are served from this address.
        for name in ("install.sh", "install.ps1"):
            shutil.copyfile(self.root / "tools" / name, self.pages / name)
        shutil.copyfile(HERE / "zensical.toml", self.out / "zensical.toml")
        tool = Path(sys.executable).with_name("zensical" + (".exe" if os.name == "nt" else ""))
        subprocess.run([tool if tool.is_file() else "zensical", "build", "--clean", "--strict"], cwd=self.out, check=True)
        self.links()
        print(f"{types} objects, {commands} commands, {scenes} gallery scenes, {len(self.jobs)} pictures and videos: "
              f"{self.out / 'site'}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=HERE.parent, help="the repository (default: this one)")
    parser.add_argument("--out", type=Path, help="where to build (default: target/docs)")
    parser.add_argument("--sifr", type=Path, help="the sifr program (default: target/release/sifr)")
    args = parser.parse_args()
    root = args.root.resolve()
    sifr = args.sifr or root / "target/release" / ("sifr.exe" if os.name == "nt" else "sifr")
    if not sifr.is_file():
        sys.exit(f"{sifr} is missing: run cargo build --release -p sifr-cli")
    try:
        Builder(root, (args.out or root / "target/docs").resolve(), sifr.resolve()).build()
    except Stop as problem:
        sys.exit(f"docs: {problem}")
    except subprocess.CalledProcessError as problem:
        sys.exit(problem.returncode)


if __name__ == "__main__":
    main()
