"""Pack a built sifr as a download, with the licences of everything in it.

    python3 tools/package.py linux-x64 --target x86_64-unknown-linux-gnu --editor editor --out dist
    python3 tools/package.py --sums dist --tag v0.1.0

The first writes dist/sifr-linux-x64.tar.gz (a .zip for Windows). The second
writes dist/SHA256SUMS, once every download is there, and checks that the tag
is this version's.
"""

import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tomllib
import zipfile


ROOT = Path(__file__).resolve().parents[1]
SOURCE = "https://github.com/Amiro17/sifr-engine"
NAMES = ("windows-x64", "macos-arm64", "macos-x64", "linux-x64", "linux-arm64")
LICENCE = re.compile(r"(licen[sc]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
README = """Sifr {version}

Turns a scene written in JSON into an animation.

    sifr demo      make a first animation and open it
    sifr studio    open the graphical editor
    sifr --help    everything else

GIFs need nothing more. MP4, WebM and MOV need FFmpeg (https://ffmpeg.org).

Guide:   https://engine.sifrstudio.app
Source:  {source}/tree/v{version}

Sifr is free software under the GNU AGPL, version 3: see LICENSE. The
videos you make are yours. The parts it is built from have licences of their
own: see THIRD-PARTY-NOTICES.txt and COPYRIGHT-library.html.
"""


def archive_name(name: str) -> str:
    return f"sifr-{name}.{'zip' if name.startswith('windows') else 'tar.gz'}"


def version() -> str:
    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


def crates(root: str, target: str) -> dict:
    """Every crate that goes into `root` on `target`, itself included."""
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target], cwd=ROOT))
    needs = {node["id"]: node["dependencies"] for node in metadata["resolve"]["nodes"]}
    packages = {package["id"]: package for package in metadata["packages"]}
    todo = [i for i, package in packages.items() if package["name"] == root]
    used = {}
    while todo:
        i = todo.pop()
        if i not in used:
            used[i] = packages[i]
            todo += needs[i]
    return used


def notices(target: str, editor: Path) -> str:
    """The licence of every crate in the program and in its editor's page,
    and of the fonts."""
    used = crates("sifr-cli", target) | crates("sifr-wasm", "wasm32-unknown-unknown")
    parts = ["Third-party notices for the sifr command"]
    for package in sorted(used.values(), key=lambda p: (p["name"], p["version"])):
        if not package["source"]:
            continue  # Sifr itself
        parts.append(f"{package['name']} {package['version']} ({package['license'] or 'see its licence file'})\n"
                     f"{package['repository'] or ''}".rstrip())
        folder = Path(package["manifest_path"]).parent
        texts = sorted(p for p in folder.iterdir() if p.is_file() and LICENCE.match(p.name))
        if not texts and not package["license"]:
            raise SystemExit(f"no licence found for {package['name']}")
        parts += [p.read_text(encoding="utf-8", errors="replace").strip() for p in texts]
    fonts = ROOT / "crates/sifr-core/fonts"
    parts += [f"{p.name}\n\n{p.read_text(encoding='utf-8').strip()}" for p in sorted(fonts.glob("*.txt"))]
    parts += [p.read_text(encoding="utf-8").strip() for p in sorted((editor / "licenses").glob("*.md"))]
    if "linux" in target:
        # The C library is linked in.
        parts += [Path(p).read_text(encoding="utf-8", errors="replace").strip()
                  for p in ("/usr/share/doc/libc6/copyright", "/usr/share/common-licenses/LGPL-2.1")]
    return f"\n\n{'-' * 72}\n\n".join(parts) + "\n"


def pack(name: str, target: str, editor: Path, out: Path) -> Path:
    windows = name.startswith("windows")
    program = "sifr.exe" if windows else "sifr"
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=ROOT))
    built = Path(metadata["target_directory"]) / target / "release" / program
    sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], cwd=ROOT, text=True).strip()
    readme = README.format(version=version(), source=SOURCE)
    if windows:
        readme = readme.replace("\n", "\r\n")
    files = {
        program: built.read_bytes(),
        "README.txt": readme.encode(),
        "LICENSE": (ROOT / "LICENSE").read_bytes(),
        "LICENSING.md": (ROOT / "LICENSING.md").read_bytes(),
        "THIRD-PARTY-NOTICES.txt": notices(target, editor).encode(),
        "COPYRIGHT-library.html": (Path(sysroot) / "share/doc/rust/COPYRIGHT-library.html").read_bytes(),
    }
    page = (editor / "index.html").read_bytes()
    if page not in files[program]:
        raise SystemExit(f"{built} was built without this editor: set SIFR_EDITOR to {editor.resolve()}")
    out.mkdir(parents=True, exist_ok=True)
    archive = out / archive_name(name)
    if windows:
        with zipfile.ZipFile(archive, "x", zipfile.ZIP_DEFLATED) as z:
            for file, data in files.items():
                z.writestr(f"sifr/{file}", data)
    else:
        with tarfile.open(archive, "x:gz") as tar:
            for file, data in files.items():
                info = tarfile.TarInfo(f"sifr/{file}")
                info.size, info.mode = len(data), 0o755 if file == program else 0o644
                tar.addfile(info, io.BytesIO(data))
    return archive


def sums(folder: Path, names=NAMES) -> None:
    files = sorted(archive_name(name) for name in names)
    found = sorted(p.name for p in folder.iterdir() if p.name != "SHA256SUMS")
    if found != files:
        raise SystemExit(f"expected {files}, found {found}")
    lines = [f"{hashlib.sha256((folder / f).read_bytes()).hexdigest()}  {f}\n" for f in files]
    (folder / "SHA256SUMS").write_text("".join(lines), encoding="ascii", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("name", nargs="?", choices=NAMES)
    parser.add_argument("--target", help="the Rust target it was built for")
    parser.add_argument("--editor", type=Path, help="the editor's page it was built with (SIFR_EDITOR)")
    parser.add_argument("--out", type=Path, default=Path("dist"))
    parser.add_argument("--sums", type=Path, metavar="FOLDER", help="write SHA256SUMS for all downloads in it")
    parser.add_argument("--tag", help="refuse a tag that is not this version's")
    args = parser.parse_args()
    if args.tag and args.tag != f"v{version()}":
        sys.exit(f"the tag is {args.tag}, but Cargo.toml says {version()}")
    if args.sums:
        sums(args.sums)
    elif args.name and args.target and args.editor:
        print(pack(args.name, args.target, args.editor, args.out))
    else:
        parser.error("give a name with --target and --editor, or --sums")
