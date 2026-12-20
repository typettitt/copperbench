import io
import json
import os
import subprocess
import sys
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from scripts import cable_test as cable


LAN = "interface: en7\nflags: <UP,HOST>\ninet 10.42.0.3 netmask 0xffffff00"


class CableTest(unittest.TestCase):
    def test_partial_and_duplicate_replies_never_create_samples(self):
        output = b"icmp_seq=1 ttl=64 time=0.25 ms\nicmp_seq=2 ttl=64 time=1"
        self.assertEqual(cable.reply_times(output), [0.25])
        output += b".23 ms\nicmp_seq=2 ttl=64 time=9 ms (DUP!)\n"
        self.assertEqual(cable.reply_times(output), [0.25, 1.23])

    def test_full_events_wait_for_final_ping_summary_before_transfer(self):
        lines = [f"1480 bytes from 10.42.0.1: icmp_seq={i} ttl=64 time=0.948 ms\n"
                 for i in range(50)]
        # Both runs have the same 34 replies at the last progress update.
        partial = "".join(lines[:34]).encode()
        for replies, verdict in [(34, "CHECK"), (50, "PASS")]:
            output = "".join(lines[:replies]) + (
                f"50 packets transmitted, {replies} packets received\n"
                "round-trip min/avg/max/stddev = 0.948/0.948/0.948/0.000 ms\n"
            )
            with self.subTest(replies=replies), TemporaryDirectory() as tmp, \
                    patch.dict(os.environ), redirect_stdout(io.StringIO()) as stream, \
                    patch.object(sys, "argv", ["cable_test.py", "--events", "--interface", "en7",
                                 "--once=Desk", "--log", str(Path(tmp) / "run.csv"),
                                 "--server", "10.42.0.2", "--peer-mbps", "10000"]), \
                    patch.object(cable, "adapters", return_value=[("en7", "Test adapter")]), \
                    patch.object(cable, "link", return_value=(1000, True, "10.42.0.3", 1500)), \
                    patch.object(cable, "run", return_value=LAN), patch.object(cable, "gateway", return_value="10.42.0.1"), \
                    patch.object(cable, "counters", side_effect=[(0, 0, 0, 0), (60, 0, 60, 0)]), \
                    patch.object(cable.subprocess, "Popen") as popen, \
                    patch.object(cable.cable_speed, "measure", return_value=("PASS", "OK")) as transfer:
                popen.return_value.communicate.side_effect = [
                    subprocess.TimeoutExpired("ping", 0.5, output=partial), (output, None)
                ]
                self.assertEqual(cable.main(), 0 if verdict == "PASS" else 1)
                events = [json.loads(line) for line in stream.getvalue().splitlines() if line.startswith("{")]
                self.assertEqual([e["event"] for e in events], ["ping", "samples", "samples", "done"])
                self.assertEqual([len(e["data"]["values"]) for e in events[1:3]], [34, replies])
                row = events[-1]["data"]
                self.assertEqual((row["status"], row["sent"], row["received"]), (verdict, "50", str(replies)))
                self.assertEqual(transfer.call_count, int(replies == 50))

    def test_slow_link(self):
        with patch.object(cable, "run", return_value="media: autoselect (100baseTX <full-duplex,flow-control>)\nstatus: active"):
            result, _ = cable.check("en7", 1000, 50)
        self.assertEqual((result["status"], result["mbps"]), ("CHECK", 100))

    def test_unplugged(self):
        with patch.object(cable, "link", return_value=None), patch.object(cable.time, "monotonic", side_effect=[0, 26]):
            self.assertEqual(cable.check("en7", 1000, 50)[0]["status"], "CHECK")

    def test_bound_ping(self):
        state = (1000, True, "10.42.0.3", 1500)
        for replies, errors, final, expected in [
            (50, 0, state, "PASS"),
            (49, 0, state, "CHECK"),
            (50, 1, state, "CHECK"),
            (50, 0, None, "CHECK"),
            (0, 0, state, "INCONCLUSIVE"),
        ]:
            with self.subTest(replies=replies, errors=errors, final=final), \
                    patch.object(cable, "link", side_effect=[state, final]), \
                    patch.object(cable, "run", return_value=LAN), patch.object(cable, "gateway", return_value="10.42.0.1"), \
                    patch.object(cable, "counters", side_effect=[(0,0,0,0), (51,errors,51,0)]), \
                    patch.object(cable.subprocess, "Popen") as popen:
                popen.return_value.communicate.return_value = (f"50 packets transmitted, {replies} packets received", None)
                self.assertEqual(cable.check("en7", 1000, 50)[0]["status"], expected)
                self.assertIn("-b en7 -S 10.42.0.3", " ".join(popen.call_args.args[0]))


class SpeedTest(unittest.TestCase):
    def test_only_direct_private_unicast_peers(self):
        check = cable.cable_speed.direct_source
        def lookup(*args):
            return LAN
        self.assertEqual(check("10.42.0.2", lookup), ("10.42.0.3", "en7"))
        for peer in ("10.42.0.0", "10.42.0.255", "10.42.0.3", "10.42.1.2",
                     "192.0.2.2", "8.8.8.8", "127.0.0.1", "224.0.0.1",
                     "169.254.1.2", "0.0.0.0", "::1", "fd00::1", "example.invalid"):
            with self.subTest(peer=peer):
                self.assertIsNone(check(peer, lookup))
        for bad in ("GATEWAY", "BROADCAST", "LOCAL", "REJECT", "BLACKHOLE"):
            self.assertIsNone(check("10.42.0.2", lambda *args: LAN.replace("HOST", bad)))
        for bad in ("", "interface: en7", LAN.replace("en7", "utun1"),
                    LAN.replace("0xffffff00", "0xff00ff00"), LAN.replace("0xffffff00", "0x0")):
            self.assertIsNone(check("10.42.0.2", lambda *args: bad))
        self.assertIsNone(check("10.42.0.2", lookup, "en0"))
        self.assertIsNone(check("10.42.0.2", lookup, "en7", "10.42.0.4"))

    def test_valid_speed(self):
        result = '{"end":{"sum_received":{"bits_per_second":941100000,"seconds":5.02}}}'
        self.assertEqual(cable.cable_speed.receiver_mbps(result,5),941.1)
        with self.assertRaises(ValueError):
            cable.cable_speed.receiver_mbps(result.replace("5.02","1.02"),5)

    def test_wrong_route(self):
        self.assertFalse(cable.cable_speed.local_peer("10.42.0.2", "en7", "10.42.0.3",
                                                       lambda *cmd: "interface: en0"))

    def test_results(self):
        speed = cable.cable_speed
        state = (1000, True, "10.42.0.3", 1500)
        for values, status in [([(940,0),(941,12)],"PASS"),([(941,None),(550,0)],"REVIEW"),
                               ([ConnectionRefusedError()],"INCONCLUSIVE")]:
            with self.subTest(status=status), patch.object(speed.shutil, "which", return_value="iperf3"), \
                    patch.object(speed, "transfer", side_effect=values):
                counts = iter([(0,0,0,0), (20,0,30,0), (21,0,31,0), (100,0,90,0)])
                row = dict(gateway="10.42.0.1", rx_errors=0, tx_errors=0, target_mbps=1000)
                speed.set_thresholds(row)
                result = speed.measure(row, "en7", "10.42.0.2",
                                       state, lambda d: state, lambda d: next(counts),
                                       lambda *cmd: LAN, lambda *a: None, lambda _: "10.42.0.1")
                self.assertEqual(result[0], status)


class HistoryTests(unittest.TestCase):
    def test_legacy_csv_and_real_samples(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            with patch.multiple(cable, LOG=root/"new.csv", TRACES=root/"cache"/"traces.json"):
                header = "time,device,cable,status\n"
                cable.LOG.write_text(header + '01,en7,wall,PASS\n02,en7,"TV, upstairs",PASS\n')
                original = cable.LOG.read_bytes()
                row = cable.history()[0]
                cable.save_trace(row, [1.15, 0.75])
                new, old = cable.history()
                self.assertEqual(new["trace"], "1.15,0.75")
                self.assertNotIn("trace", old)
                self.assertEqual(original, cable.LOG.read_bytes())
                cable.TRACES.write_text("broken")
                self.assertEqual(len(cable.history()), 2)

    def test_trace_retention(self):
        with TemporaryDirectory() as tmp, patch.object(cable, "TRACES", Path(tmp)/"samples.json"):
            for i in range(52):
                cable.save_trace(dict(time=str(i), device="en7", cable="test"), [i])
            self.assertEqual(list(cable.read_traces().values()), list(map(str,range(2,52))))
