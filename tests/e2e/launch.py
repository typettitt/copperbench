"""Test bundle entry point. Run the real backend with an isolated home and fake tools."""
import os
import shutil
from pathlib import Path
import runpy
import sys

home = Path(os.environ["COPPERBENCH_TEST_HOME"]).resolve()
assert (home / "scenario.json").is_file()
tools = home / "bin"
os.environ.update(HOME=str(home), PATH=str(tools))
os.chdir(home)


def only_fakes(event, args):
    if event == "subprocess.Popen":
        exe = Path(args[0])
        if not exe.is_absolute():
            exe = tools / exe
        if not exe.is_symlink() or exe.resolve() != home / "fake.py":
            raise RuntimeError(f"Refusing non-fixture command {exe}")
    if event.startswith("socket."):
        raise RuntimeError(f"Unexpected network operation {event}")


# Restrict discovery too, since the CLI appends Homebrew paths to PATH.
original_which = shutil.which
shutil.which = lambda cmd: original_which(cmd, path=str(tools))
sys.addaudithook(only_fakes)
sys.path.insert(0, str(home / "backend"))
runpy.run_path(str(home / "backend/cable_test.py"), run_name="__main__")
