import shutil
import subprocess
import tempfile
from pathlib import Path

from support import HERE, SCRIPTS, Sandbox


class Dashboard(Sandbox):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory(prefix="CopperBench-Driver-")
        cls.addClassCleanup(tmp.cleanup)
        bundle = Path(tmp.name) / "CopperBenchTests.app/Contents"
        cls.driver = bundle / "MacOS/Driver"
        cls.driver.parent.mkdir(parents=True)
        resources = bundle / "Resources"
        resources.mkdir()
        shutil.copy(HERE / "launch.py", resources / "cable_test.py")
        subprocess.run(["swiftc", "-parse-as-library", "-D", "COPPERBENCH_E2E",
                        SCRIPTS / "CopperBench.swift", HERE / "DashboardDriver.swift",
                        "-o", cls.driver], check=True)

    def dashboard(self, scenario):
        self.execute(scenario, executable=self.driver)

    def test_full_quick_and_search(self):
        self.dashboard("PASS")
        self.assertEqual(len(self.history()), 2)
        self.assertEqual(len(self.calls("iperf3")), 2)
        self.assertEqual(len(self.calls("ping")), 2)

    def test_reopen(self):
        self.once(label="Desk")
        self.dashboard("reopen")

    def test_offline(self):
        self.configure(ports=[])
        self.dashboard("offline")
        self.assertFalse(self.csv.exists())

    def test_busy_peer(self):
        self.configure(upload="busy")
        self.dashboard("INCONCLUSIVE")

    def test_slow_peer(self):
        self.configure(download=450)
        self.dashboard("REVIEW")

    def test_downshift(self):
        self.configure(media="100baseTX")
        self.dashboard("CHECK")

    def test_cancel(self):
        self.configure(hold="download")
        self.dashboard("cancel")
        self.assertFalse(self.csv.exists())
