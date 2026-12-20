#!/usr/bin/python3
"""Launch a trusted CopperBench debug package on a private virtual display."""
import argparse
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def inspect_launch(binary, work, screenshot):
    import gi
    gi.require_version("Gdk", "3.0")
    from gi.repository import Gdk

    env = dict(os.environ, GDK_BACKEND="x11", XDG_DATA_HOME=str(work / "data"),
               XDG_CONFIG_HOME=str(work / "config"), XDG_CACHE_HOME=str(work / "cache"))
    db = work / "data/app.copperbench.desktop/runs.sqlite3"
    root = Gdk.get_default_root_window()
    with subprocess.Popen([binary], env=env, cwd=work) as process:
        try:
            deadline = time.monotonic() + 45
            previous = None
            stable_since = None
            while time.monotonic() < deadline:
                require(process.poll() is None, "App exited before rendering")
                if db.is_file():
                    frame = Gdk.pixbuf_get_from_window(root, 0, 0, 1160, 800)
                    # Look for the dashboard background and mint primary button.
                    pixels = frame.get_pixels()
                    # Wait for bundled fonts and WebKit's first paint to settle.
                    if pixels != previous:
                        previous = pixels
                        stable_since = time.monotonic()
                    elif (stable_since is not None and time.monotonic() - stable_since >= 2 and
                            pixels.count(bytes.fromhex("0b111a")) > 10000 and
                            pixels.count(bytes.fromhex("62e5bd")) > 1000):
                        break
                time.sleep(0.5)
            else:
                raise RuntimeError("No rendered dashboard and history database within 45s")
            connection = sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)
            try:
                count = connection.execute("SELECT COUNT(*) FROM runs").fetchone()[0]
                require(count == 0, "Unexpected data in fresh history")
            finally:
                connection.close()
            frame.savev(str(screenshot), "png", [], [])
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("--installed", action="store_true",
                        help="Also compare the installed app on a disposable guest")
    args = parser.parse_args()
    require(os.geteuid() != 0, "Run as a normal user")
    package = args.package.resolve(strict=True)
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        tree = root / "package"
        subprocess.run(["dpkg-deb", "-x", package, tree], check=True)
        for name in ("LICENSE", "NOTICE"):
            path = Path("usr/lib/CopperBench") / name
            require((tree / path).read_bytes() == (Path(__file__).resolve().parents[1] / name).read_bytes(),
                    f"Unexpected {name} contents")
        launcher = (tree / "usr/share/applications/CopperBench.desktop").read_text()
        require("Exec=copperbench" in launcher.splitlines(), "Unexpected desktop entry")
        out = Path(tempfile.mkdtemp(prefix="copperbench-deb-", dir=Path.cwd()))
        for variant in (["unpacked", "installed"] if args.installed else ["unpacked"]):
            work = root / variant
            work.mkdir()
            binary = (tree if variant == "unpacked" else Path("/")) / "usr/bin/copperbench"
            inspect_launch(binary, work, out / f"{variant}.png")
        if args.installed:
            require((out / "unpacked.png").read_bytes() == (out / "installed.png").read_bytes(),
                    f"Rendered frames differ. Review {out}")
        print(f"Dashboard and fresh history verified. Screenshots in {out}")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--private-display"]:
        del sys.argv[1]
        main()
    else:
        os.execvp("dbus-run-session", [
            "dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1160x800x24",
            sys.executable, __file__, "--private-display", *sys.argv[1:],
        ])
