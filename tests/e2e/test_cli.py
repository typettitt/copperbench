import csv
import json
from support import Sandbox, FULL, SERVER, HERE


class Workflow(Sandbox):
    def test_quick_and_reopen(self):
        self.configure(dhcp_wait=2)
        label = 'Hall, "east" · 🧰' + "x" * 180
        self.assertEqual(self.history(), [])
        row = self.once("--count", "4", label=label)
        self.assertEqual(row["mode"], "Quick")
        self.assertEqual([row[k] for k in ("avg_ms", "max_ms", "jitter_ms")], ["1.500", "2.000", "0.500"])
        self.assertEqual(self.history(), [dict(row, trace="1.0,2.0,1.0,2.0")])
        self.assertEqual(self.calls("iperf3"), [])
        self.assertEqual(self.calls("ping")[0], ["-n","-b","en7","-S","10.42.0.3","-D",
                                                "-s","1472","-i","0.2","-W","1000","-c","4","10.42.0.1"])
        with self.csv.open(newline="") as f:
            self.assertEqual(list(csv.DictReader(f)), [row])

    def test_full_and_reference(self):
        row = self.once(*FULL)
        self.assertEqual([e["event"] for e in self.events], ["ping", "samples", "upload", "download", "done"])
        ping, _, upload, download, _ = [event["data"] for event in self.events]
        self.assertTrue(ping["upload_min_mbps"])
        self.assertEqual(upload["rx_errors"], "0")
        self.assertNotIn("status", upload)
        self.assertNotIn("reason", download)
        self.assertEqual(download["upload_mbps"], row["upload_mbps"])
        self.assertFalse(download.get("download_mbps"))
        up, down = self.calls("iperf3")
        for args in (up, down):
            self.assertEqual(args[args.index("-B")+1], "10.42.0.3%en7")
            self.assertEqual(args[args.index("-c")+1], SERVER)
        self.assertNotIn("-R", up)
        self.assertIn("-R", down)
        self.configure(download=845)
        after = self.once(*FULL, "--reference", row["time"], label="After", status="REVIEW")
        self.assertEqual(after["download_min_mbps"], "846.0")
        self.assertEqual(after["reference_time"], row["time"])
        self.assertEqual(len(self.history()), 2)
        self.execute("--once", "Other", *FULL, "--reference", row["time"], "--target", "2500", code=2)
        self.assertEqual(len(self.history()), 2)

    def test_probe_and_explicit_selection(self):
        self.configure(ports=[])
        self.assertEqual(json.loads(self.execute("--probe")[0]), [])
        self.assertIn("No Ethernet adapter", self.execute("--once", "A", code=2)[1])
        self.configure(ports=["en8", "en7"], inactive=["en8"])
        ports = json.loads(self.execute("--probe")[0])
        self.assertEqual([(p["dev"], p["speed"]) for p in ports], [("en8", 0), ("en7", 1000)])
        self.execute("--once", "B", code=2)
        self.execute("--interface", "en0", "--once", "C", code=2)
        self.assertFalse(self.csv.exists())
        self.assertEqual(self.once("--interface", "en7")["device"], "en7")

    def test_interactive_legacy_csv(self):
        self.csv.write_text('time,device,cable,status\n2001,en7,"Old, jack",PASS\n')
        self.execute("--count", "2", stdin="=SUM(1)\nNext\n\n")
        self.assertEqual({r["cable"] for r in self.history()}, {"Old, jack", "'=SUM(1)", "Next"})
        self.assertEqual(len(self.calls("ping")), 2)

    def test_damaged_csv_is_preserved(self):
        original = b'time,device,cable\n2001,en7,"bad'
        self.csv.write_bytes(original)
        _, err = self.execute("--once", "A", code=2)
        self.assertIn("Could not save", err)
        self.assertEqual(self.csv.read_bytes(), original)

    def test_invalid_options(self):
        for options in [("--target","0"), ("--count","0"), ("--count","3001"),
                        ("--server","invalid"), ("--peer-mbps","1000"), ("--reference","x")]:
            with self.subTest(options=options):
                self.execute("--once", "A", *options, code=2)
        self.assertFalse(self.csv.exists())

    def test_missing_iperf(self):
        # Hide even a locally installed iPerf3 in this scenario.
        (self.home / "bin/iperf3").unlink()
        self.assertIn("Install iPerf3", self.once(*FULL, status="INCONCLUSIVE")["reason"])


def scenario_test(config, status, expected, args=FULL):
    def run(self):
        self.configure(**config)
        row = self.once(*args, status=status)
        for key, value in expected.items():
            self.assertEqual(row[key], value, row)
        saved, = self.history()
        saved.pop("trace", None)
        self.assertEqual(saved, row)
        if status == "CHECK" and not config.get("unplug"):
            self.assertEqual(self.calls("iperf3"), [])
    return run


class Conditions(Sandbox):
    test_half_duplex = scenario_test(dict(duplex="half"), "CHECK", dict(sent=""))
    test_ping_denied = scenario_test(dict(denied=True), "INCONCLUSIVE", dict(received="", avg_ms=""))
    test_blocked = scenario_test(dict(received=0), "INCONCLUSIVE", dict(received="0", avg_ms=""))
    test_loss = scenario_test(dict(received=49), "CHECK", dict(received="49"))
    test_errors = scenario_test(dict(errors=2), "CHECK", dict(rx_errors="2"))
    test_ping_reset = scenario_test(dict(reset=2), "INCONCLUSIVE", dict(rx_errors=""))
    test_download_reset = scenario_test(dict(reset=6), "INCONCLUSIVE", dict(download_mbps=""))
    test_wifi = scenario_test(dict(routes=["en0"]), "INCONCLUSIVE", dict(upload_mbps=""))
    test_route_change = scenario_test(dict(routes=["en7","en0"]), "INCONCLUSIVE", dict(upload_mbps=""))
    test_busy = scenario_test(dict(upload="busy"), "INCONCLUSIVE", dict(upload_mbps=""))
    test_partial = scenario_test(dict(download="partial"), "INCONCLUSIVE",
                                 dict(upload_mbps="940.0", download_mbps=""))
    test_short = scenario_test(dict(seconds=1), "INCONCLUSIVE", dict(upload_mbps=""))
    test_local_host = scenario_test({}, "INCONCLUSIVE", dict(upload_mbps=""), ("--server","10.42.0.3"))
    test_public_host = scenario_test({}, "INCONCLUSIVE", dict(upload_mbps=""), ("--server","8.8.8.8"))
    test_unplug_ping = scenario_test(dict(unplug="ping"), "CHECK", dict(upload_mbps=""))
    test_unplug_upload = scenario_test(dict(unplug="upload"), "CHECK", dict(upload_mbps=""))
    test_unplug_download = scenario_test(dict(unplug="download"), "CHECK", dict(download_mbps=""))

    test_ip_change = scenario_test(dict(new_ip="10.42.0.4"), "CHECK", dict(upload_mbps=""))
    test_mtu_change = scenario_test(dict(new_mtu=1400), "CHECK", dict(upload_mbps=""))

    def test_off_lan_gateway_never_starts_ping_or_transfer(self):
        for gateway in ("8.8.8.8", "192.0.2.1", "10.42.1.1", "10.42.0.255"):
            with self.subTest(gateway=gateway):
                self.configure(gateways=[gateway])
                self.once(*FULL, status="INCONCLUSIVE")
                self.assertEqual(self.calls("ping"), [])
                self.assertEqual(self.calls("iperf3"), [])

    def test_off_subnet_server_never_starts_iperf(self):
        self.once("--server", "10.42.1.2", status="INCONCLUSIVE")
        self.assertEqual(self.calls("iperf3"), [])

    def test_gateway_changed_before_upload(self):
        self.configure(gateways=["10.42.0.1", "10.42.0.1", "10.42.0.254"])
        self.once(*FULL, status="INCONCLUSIVE")
        self.assertEqual(self.calls("iperf3"), [])

    def test_route_changed_before_download(self):
        self.configure(routes=["en7", "en7", "en0"])
        row = self.once(*FULL, status="INCONCLUSIVE")
        self.assertEqual(row["upload_mbps"], "940.0")
        self.assertEqual(row["download_mbps"], "")
        upload, = self.calls("iperf3")
        self.assertNotIn("-R", upload)

    def cancel_at(self, phase):
        self.configure(hold=phase)
        self.execute("--once", "Stop", *FULL, code=130, cancel=True)
        self.assertTrue((self.home / "holding").exists())
        self.assertFalse(self.csv.exists())

    def test_cancel_ping(self):
        self.cancel_at("ping")

    def test_cancel_upload(self):
        self.cancel_at("upload")

    def test_cancel_download(self):
        self.cancel_at("download")

class Rates(Sandbox):
    """Shared numeric cases use Mbps and JSON null for missing transfers."""


def rate_test(case):
    media = {100:"100baseTX", 1000:"1000baseT", 2500:"2.5Gbase-T", 5000:"5Gbase-T", 10000:"10Gbase-T"}
    config = dict(media=media[case["link"]], upload=case["upload"], download=case["download"])
    args = FULL + ("--target", str(case["target"]))
    if "peer" in case:
        args += ("--peer-mbps", str(case["peer"]))
    expected = dict(mbps=str(case["link"]), target_mbps=str(case["target"]),
                    peer_mbps=str(case.get("peer", "")))
    for key in ("upload", "download"):
        expected[key + "_mbps"] = "" if case[key] is None else str(float(case[key]))
        expected[key + "_min_mbps"] = str(round(case["target"] * .8, 1))
    return scenario_test(config, case["status"], expected, args)


for case in json.loads((HERE / "rates.json").read_text()):
    setattr(Rates, "test_" + case["name"], rate_test(case))
