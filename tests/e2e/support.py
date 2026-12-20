import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time
import unittest

HERE = Path(__file__).resolve().parent
SCRIPTS = HERE.parents[1] / "scripts"
SERVER = "10.42.0.2"
FULL = ("--server", SERVER)


class Sandbox(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="CopperBench-E2E-")
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name).resolve()
        self.env = dict(HOME=str(self.home), COPPERBENCH_TEST_HOME=str(self.home),
                        PATH="/usr/bin:/bin", PYTHONDONTWRITEBYTECODE="1", LC_ALL="en_US.UTF-8")
        self.csv = self.home / "CopperBench.csv"
        (self.home / "backend").mkdir()
        for script in ("cable_test.py", "cable_speed.py"):
            shutil.copy(SCRIPTS / script, self.home / "backend")
        shutil.copy(SCRIPTS / "test-cables.command", self.home)
        shutil.copy(HERE / "launch.py", self.home / "cable_test.py")
        shutil.copy(HERE / "fake.py", self.home)
        (self.home / "fake.py").chmod(0o700)
        (self.home / "bin").mkdir()
        for tool in ("networksetup", "route", "ping", "ifconfig", "netstat", "iperf3"):
            (self.home / "bin" / tool).symlink_to(self.home / "fake.py")
        self.configure()

    def configure(self, **scenario):
        (self.home / "scenario.json").write_text(json.dumps(scenario))

    def calls(self, tool):
        return [row[1:] for row in map(json.loads, (self.home / "calls.jsonl").read_text().splitlines())
                if row[0] == tool]

    def execute(self, *args, code=0, stdin=None, executable=None, cancel=False):
        cmd = [executable or self.home / "test-cables.command", *args]
        with subprocess.Popen(cmd, env=self.env, cwd=self.home, start_new_session=True,
                              text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE) as proc:
            try:
                if cancel:
                    marker = self.home / "holding"
                    deadline = time.monotonic() + 12
                    while not marker.exists() and proc.poll() is None:
                        self.assertLess(time.monotonic(), deadline, "Child did not reach requested phase")
                        time.sleep(.025)
                    if marker.exists():
                        proc.terminate()
                out, err = proc.communicate(stdin, timeout=20)
                self.assertEqual(proc.returncode, code, (cmd, out, err))
                self.assertNotIn("Traceback", err)
                if (self.home / "holding").exists():
                    pid = int((self.home / "holding").read_text())
                    with self.assertRaises(ProcessLookupError, msg=f"Child {pid} survived cancellation"):
                        os.kill(pid, 0)
                return out, err
            finally:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass

    def once(self, *args, label="Office", status="PASS"):
        out, _ = self.execute("--events", "--once=" + label, *args, code=0 if status == "PASS" else 1)
        events = [json.loads(line) for line in out.splitlines() if line.startswith("{")]
        self.assertEqual([e["event"] for e in events].count("done"), 1)
        self.assertEqual(events[-1]["event"], "done")
        row = events[-1]["data"]
        self.assertEqual(row["status"], status, row)
        self.assertTrue(all(isinstance(v, str) for v in row.values()))
        self.events = events
        return row

    def history(self):
        return json.loads(self.execute("--history")[0])
