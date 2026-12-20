import unittest
from unittest.mock import patch

from scripts import cable_test as cable
from scripts import cable_speed as speed


LAN = "interface: en7\nflags: <UP,HOST>\ninet 10.42.0.3 netmask 0xffffff00"


class RateTests(unittest.TestCase):
    def assess(self, target, up, down, peer="", reference=None):
        row = dict(target_mbps=target, peer_mbps=peer, upload_mbps=up, download_mbps=down)
        speed.set_thresholds(row, reference)
        return speed.assess(row)[0]

    def test_intentional_fast_ethernet(self):
        self.assertEqual(self.assess(100, 94, 93), "PASS")

    def test_gigabit(self):
        self.assertEqual(self.assess(1000, 941, 800), "PASS")
        self.assertEqual(self.assess(1000, 799, 941), "REVIEW")

    def test_gigabit_peer(self):
        self.assertEqual(self.assess(2500, 940, 941, 1000), "LIMITED")

    def test_multigig_and_reference(self):
        for target in cable.RATES:
            self.assertEqual(self.assess(target, target*.8, target*.9), "PASS")
            self.assertEqual(self.assess(target, target*.8, target*.79), "REVIEW")
        self.assertEqual(self.assess(10000, 940, 940), "REVIEW")
        self.assertEqual(self.assess(10000, 940, 940, 1000), "LIMITED")
        ref = dict(upload_mbps="950", download_mbps="850")
        self.assertEqual(self.assess(1000, 854, 900, reference=ref), "REVIEW")
        self.assertEqual(self.assess(1000, 855, 800, reference=ref), "PASS")
        self.assertEqual(self.assess(1000, 855, 799, reference=ref), "REVIEW")


class FailureTests(unittest.TestCase):
    state = (1000, True, "10.42.0.3", 1500)

    def test_no_adapter(self):
        import io
        with patch.object(cable, "adapters", return_value=[]), patch("sys.stderr", new_callable=io.StringIO) as err, \
                patch("sys.argv", ["test", "--once", "wall"]), self.assertRaises(SystemExit):
            cable.main()
        self.assertIn("No Ethernet adapter", err.getvalue())

    def test_ping_conditions(self):
        waiting = (1000, True, "", 1500)
        for output, end, expected in [
            (("5 packets transmitted, 5 packets received", None), (15,0,15,0), "PASS"),
            (("5 packets transmitted, 0 packets received", None), (15,0,15,0), "INCONCLUSIVE"),
            (("5 packets transmitted, 5 packets received", None), (0,0,0,0), "INCONCLUSIVE"),
            (PermissionError(), None, "INCONCLUSIVE"),
        ]:
            with self.subTest(output=output, end=end), patch.object(cable.time, "sleep") as sleep, \
                    patch.object(cable, "link", side_effect=[waiting, self.state, self.state]), \
                    patch.object(cable, "run", return_value=LAN), patch.object(cable, "gateway", return_value="10.42.0.1"), \
                    patch.object(cable, "counters", side_effect=[(10,0,10,0), end]), \
                    patch.object(cable.subprocess, "Popen") as popen:
                if isinstance(output, Exception):
                    popen.side_effect = output
                else:
                    popen.return_value.communicate.return_value = output
                row, _ = cable.check("en7", 1000, 5)
                sleep.assert_called_once()
                self.assertEqual(row["status"], expected)
                if end == (0,0,0,0):
                    self.assertEqual(row["rx_errors"], "")
                if isinstance(output, tuple) and " 0 packets" in output[0]:
                    self.assertEqual(row["received"], 0)

    def test_transfer_failures(self):
        for results, status in [
            ([speed.LinkChanged()], "CHECK"),
            ([(900, 7), speed.LinkChanged()], "CHECK"),
            ([ValueError("server busy")], "INCONCLUSIVE"),
            ([(900, 7), KeyError("end")], "INCONCLUSIVE"),
            ([PermissionError()], "INCONCLUSIVE"),
            ([TimeoutError()], "INCONCLUSIVE"),
        ]:
            with self.subTest(results=results), patch.object(speed.shutil, "which", return_value="iperf3"), \
                    patch.object(speed, "transfer", side_effect=results):
                counts = iter([(0,0,0,0), (20,0,30,0), (21,0,31,0)])
                row = dict(gateway="10.42.0.1", rx_errors=0, tx_errors=0)
                outcome, _ = speed.measure(row, "en7", "10.42.0.2", self.state,
                                           lambda _: self.state, lambda _: next(counts),
                                           lambda *cmd: LAN, lambda *a: None, lambda _: "10.42.0.1")
                self.assertEqual(outcome, status)
                self.assertEqual(row.get("upload_mbps"), 900 if len(results) == 2 else None)
                self.assertEqual(row.get("upload_retransmits"), "7" if len(results) == 2 else None)
                self.assertNotIn("download_retransmits", row)
                self.assertNotIn("download_mbps", row)

    def test_bad_reports(self):
        for report in ('{"error":"server is busy"}', '{"end":', 'null', '{}',
                       '{"end":{"sum_received":{"seconds":5,"bits_per_second":NaN}}}'):
            with self.assertRaises((KeyError, ValueError)):
                speed.receiver_mbps(report, 5)

    def test_cancel_reaps_children(self):
        for ping in (True, False):
            with self.subTest(ping=ping), patch.object(cable, "link", return_value=self.state), \
                    patch.object(cable, "run", return_value=LAN), patch.object(cable, "gateway", return_value="10.42.0.1"), \
                    patch.object(cable, "counters"), patch.object(cable.subprocess, "Popen") as popen:
                proc = popen.return_value
                proc.__enter__.return_value = proc
                proc.poll.return_value = None
                proc.communicate.side_effect = [KeyboardInterrupt(), ("", "")]
                with self.assertRaises(KeyboardInterrupt):
                    if ping:
                        cable.check("en7", 1000, 5)
                    else:
                        speed.transfer("iperf3", "10.42.0.2", "en7", self.state[2], False, lambda: True)
                proc.kill.assert_called_once()
                self.assertEqual(proc.communicate.call_count, 2)


class ResultTests(unittest.TestCase):
    def test_sender_retransmits_are_optional_nonnegative_integers(self):
        import json

        # Do not substitute per-interval or receiver counts for sender totals.
        report = {
            "intervals": [{"sum": {"retransmits": 8}}],
            "end": {"sum_received": {"seconds": 5, "bits_per_second": 940000000, "retransmits": 9}},
        }
        self.assertEqual(speed.transfer_metrics(json.dumps(report), 5), (940, None))
        for value in [None, False, True, -1, 3.5, "4", {}, []]:
            with self.subTest(count=value):
                report["end"]["sum_sent"] = {"retransmits": value}
                self.assertEqual(speed.transfer_metrics(json.dumps(report), 5), (940, None))
        report["end"]["sum_sent"] = []
        self.assertEqual(speed.transfer_metrics(json.dumps(report), 5), (940, None))

    def test_sender_counts_on_done_do_not_change_scoring_or_csv(self):
        import csv
        import io
        import json
        import tempfile
        from pathlib import Path

        def report(reverse, count):
            return json.dumps({"end": {
                "sum_received": {"seconds": 5, "bits_per_second": 940000000},
                "sum_sent": {"sender": not reverse, "retransmits": count},
            }}), ""

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "results.csv"
            args = ["test", "--once", "Desk", "--log", str(path), "--events",
                    "--server", "10.42.0.2", "--target", "1000"]
            with patch("sys.argv", args), patch("sys.stdout", new_callable=io.StringIO) as out, \
                    patch.object(cable, "adapters", return_value=[("en7", "USB")]), \
                    patch.object(cable, "link", return_value=FailureTests.state), \
                    patch.object(cable, "check", return_value=(
                        dict(status="PASS", gateway="10.42.0.1", mbps=1000, rx_errors=0, tx_errors=0), FailureTests.state)), \
                    patch.object(cable, "run", return_value="gateway: 10.42.0.1\n" + LAN), \
                    patch.object(cable, "counters", side_effect=[(0,0,0,0),(1,0,1,0),(1,0,1,0),(2,0,2,0)]), \
                    patch.object(speed.shutil, "which", return_value="iperf3"), \
                    patch.object(speed.subprocess, "Popen") as popen:
                proc = popen.return_value.__enter__.return_value
                proc.returncode = 0
                proc.communicate.side_effect = [report(False, 0), report(True, 27)]
                self.assertEqual(cable.main(), 0)
                self.assertEqual(["-R" in call.args[0] for call in popen.call_args_list], [False, True])
            event = json.loads(out.getvalue().splitlines()[-1])
            self.assertEqual(event["event"], "done")
            row = event["data"]
            self.assertEqual(row.pop("upload_retransmits"), "0")
            self.assertEqual(row.pop("download_retransmits"), "27")
            self.assertEqual(row["status"], "PASS")
            with path.open(newline="") as source:
                reader = csv.DictReader(source)
                self.assertEqual(reader.fieldnames, cable.FIELDS)
                self.assertEqual(list(reader), [row])

    def test_round_trip(self):
        import io
        import json
        import tempfile
        from pathlib import Path

        with tempfile.TemporaryDirectory() as tmp, patch.object(cable, "TRACES", Path(tmp)/"trace"):
            path = Path(tmp)/"history.csv"
            path.write_text('time,device,cable,custom\n01,en7,"TV, upstairs",keep\n')
            args = ["test", "--once", "wall", "--log", str(path), "--target", "100",
                    "--server", "10.42.0.2", "--events"]
            state = (100, True, "10.42.0.3", 1500)
            with patch("sys.argv", args), patch("sys.stdout", new_callable=io.StringIO) as out, \
                    patch.object(cable, "adapters", return_value=[("en7", "USB")]), \
                    patch.object(cable, "link", return_value=state), \
                    patch.object(cable, "check", return_value=(
                        dict(status="PASS", gateway="10.42.0.1", mbps=100, rx_errors=0, tx_errors=0), state)), \
                    patch.object(cable, "run", return_value="gateway: 10.42.0.1\n" + LAN), \
                    patch.object(cable, "counters", side_effect=[(0,0,0,0),(1,0,1,0),(1,0,1,0),(2,0,2,0)]), \
                    patch.object(speed.shutil, "which", return_value="iperf3"), \
                    patch.object(speed, "transfer", side_effect=[(94, None), (93, None)]):
                self.assertEqual(cable.main(), 0)
            event = json.loads(out.getvalue().splitlines()[-1])
            row, old = cable.history(path)
            self.assertEqual(event["data"], row)
            self.assertEqual((row["mode"], row["schema_version"]), ("Full", "1"))
            self.assertEqual((row["rx_errors"], row["avg_ms"]), ("0", ""))
            self.assertEqual(old["cable"], "TV, upstairs")
            self.assertIn("keep", path.read_text())
            self.assertEqual(cable.find_reference(path, row["time"], row)["upload_mbps"], "94")
            with self.assertRaises(ValueError):
                cable.find_reference(path, row["time"], dict(row, server="10.42.0.5"))


class VerificationTests(unittest.TestCase):
    def test_mac_media(self):
        for media, expected in zip(["100baseTX", "1000baseT", "2.5Gbase-T", "5Gbase-T", "10Gbase-T"], cable.RATES):
            with patch.object(cable, "run", return_value=f"media: {media} <full-duplex>\nstatus: active"):
                self.assertEqual(cable.link("en7")[:2], (expected, True))
        with patch.object(cable, "run", return_value=""):
            self.assertEqual(cable.check("en7", 1000, 5)[0]["status"], "INCONCLUSIVE")

    def test_transfer_without_ethernet_evidence(self):
        for end, route in [((10,0,10,0), "en7"), ((0,0,0,0), "en7"), ((12,0,12,0), "en0")]:
            with patch.object(speed.shutil, "which", return_value="iperf3"), \
                    patch.object(speed, "transfer", return_value=(940, 12)):
                counts = iter([(10,0,10,0), end])
                routes = iter([LAN, LAN.replace("en7", route)])
                state = FailureTests.state
                row = dict(gateway="10.42.0.1", rx_errors=0, tx_errors=0)
                status, _ = speed.measure(row, "en7", "10.42.0.2", state, lambda _: state,
                                          lambda _: next(counts), lambda *cmd: LAN if cmd[0] == "ifconfig" else next(routes), lambda *a: None, lambda _: "10.42.0.1")
                self.assertEqual(status, "INCONCLUSIVE")
                self.assertNotIn("upload_mbps", row)
                self.assertNotIn("upload_retransmits", row)
