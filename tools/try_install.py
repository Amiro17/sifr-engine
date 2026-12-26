"""Install a packed download as a new user would, and make the first animation
and open the editor.

    python3 tools/try_install.py linux-x64 dist

It serves the download on this computer, runs the real installer against it
into a temporary folder, then runs `sifr demo` and `sifr studio` with an empty
PATH: no FFmpeg, no Node.js, no compiler, nothing. It never touches your own PATH, except on a build
machine, where that is tried too.
"""

import argparse
import functools
import http.server
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.request

from package import NAMES, archive_name, sums, version


HERE = Path(__file__).resolve().parent


class Quiet(http.server.SimpleHTTPRequestHandler):
    extensions_map = {".ps1": "text/plain", ".sh": "text/plain", "": "application/octet-stream"}

    def log_message(self, *args):
        pass


def run(command, env, **kwargs):
    done = subprocess.run(command, env=env, capture_output=True, text=True, timeout=300, **kwargs)
    print(done.stdout + done.stderr, flush=True)
    return done


def install(name: str, address: str, work: Path, home: Path, **more) -> tuple[subprocess.CompletedProcess, Path]:
    windows = name.startswith("windows")
    env = {**os.environ, "SIFR_DOWNLOAD": address, "HOME": str(home), "SHELL": "/bin/bash", **more}
    if windows:
        env["SIFR_INSTALL"] = str(home / "a folder/sifr")
        if not os.environ.get("GITHUB_ACTIONS"):
            env["SIFR_NO_PATH"] = "1"
        # Running it must not end the terminal it was pasted into.
        script = f"irm {address}/install.ps1 | iex; 'still here'"
        done = run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script], env, cwd=work)
        return done, home / "a folder/sifr/sifr.exe"
    return run(["sh", "-c", f"curl -fsSL {address}/install.sh | sh"], env, cwd=work), home / ".sifr/sifr"


def try_editor(program: Path, scene: Path, env: dict) -> None:
    editor = subprocess.Popen([program, "--json", "studio", scene, "--no-open", "--port", "0"],
                              env=env, stdout=subprocess.PIPE, text=True)
    try:
        url = json.loads(editor.stdout.readline())["url"]

        def get(path: str, **kwargs) -> bytes:
            with urllib.request.urlopen(urllib.request.Request(url + path, **kwargs), timeout=60) as reply:
                return reply.read()

        files = re.findall(r'(?:src|href)="/(assets/[^"]+)"', get("").decode())
        assert files and all(get(file) for file in files), "the editor's page is not whole"
        assert json.loads(get("__sifr/scene"))["text"] == scene.read_text(encoding="utf-8")
        gif = scene.with_suffix(".gif")
        gif.unlink()
        get("__sifr/export", data=b'{"format": "gif", "size": "320x180"}')
        end = time.monotonic() + 60
        while not gif.exists():
            assert time.monotonic() < end, "the editor made no GIF"
            time.sleep(0.1)
        print("The editor opens and makes a GIF", flush=True)
    finally:
        editor.kill()
        editor.wait()


def try_install(name: str, dist: Path) -> None:
    windows = name.startswith("windows")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temporary:
        work = Path(temporary)
        web, home = work / "web", work / "home"
        web.mkdir(), home.mkdir()
        shutil.copy(dist / archive_name(name), web)
        sums(web, [name])
        for script in ("install.sh", "install.ps1"):
            shutil.copy(HERE / script, web)
        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Quiet, directory=web))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        address = f"http://127.0.0.1:{server.server_port}"

        # Twice: again is how it is updated.
        for _ in range(2):
            done, program = install(name, address, work, home)
            assert done.returncode == 0 and f"Installed sifr {version()}" in done.stdout, "it did not install"
            assert not windows or "still here" in done.stdout
        assert {p.name for p in program.parent.iterdir()} == {
            program.name, "README.txt", "LICENSE", "LICENSING.md", "THIRD-PARTY-NOTICES.txt", "COPYRIGHT-library.html"}
        if not windows:
            rc = home / (".bash_profile" if name.startswith("macos") else ".bashrc")
            assert rc.read_text().count("# sifr") == 1, "PATH is set once"
            found = run(["bash", "-c", f". '{rc}'; command -v sifr"], {"HOME": str(home), "PATH": "/usr/bin:/bin"})
            assert found.stdout.strip() == str(program)
        elif os.environ.get("GITHUB_ACTIONS"):
            look = "[Environment]::GetEnvironmentVariable('Path', 'User')"
            path = run(["powershell", "-NoProfile", "-Command", look], os.environ).stdout.strip().split(";")
            assert path.count(str(program.parent)) == 1, "PATH is set once"

        # The first animation, on a computer with nothing else.
        first = work / "first"
        first.mkdir()
        bare = {k: v for k, v in os.environ.items() if k.upper() in ("SYSTEMROOT", "TEMP", "TMP")} | {"PATH": ""}
        start = time.monotonic()
        made = run([program, "--json", "demo"], bare, cwd=first)
        assert made.returncode == 0, "the demo failed"
        report = json.loads(made.stdout)
        assert (first / report["written"]).read_bytes()[:6] == b"GIF89a"
        print(f"The first animation took {time.monotonic() - start:.1f} s", flush=True)

        # The editor opens, holds that scene, and makes a GIF of it.
        try_editor(program, first / "demo.json", bare)

        # A damaged download changes nothing.
        (web / "SHA256SUMS").write_text(f"{'0' * 64}  {archive_name(name)}\n")
        before = program.stat().st_mtime_ns
        done, _ = install(name, address, work, home)
        assert "damaged" in done.stderr + done.stdout and program.stat().st_mtime_ns == before
        server.shutdown()
    print(f"{name}: installs and runs")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("name", choices=NAMES)
    parser.add_argument("dist", type=Path)
    args = parser.parse_args()
    try_install(args.name, args.dist)
