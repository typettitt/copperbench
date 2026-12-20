"""Test the Linux peer helper against a synthetic sysfs and process table."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from server import prepare_peer as peer


ADDRESS = "10.42.0.2"
LISTENER = f"LISTEN 0 4096 {ADDRESS}:5201 0.0.0.0:*\n"


class PeerTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.interface = root / "eth0"
        (self.interface / "device").mkdir(parents=True)
        for name, value in (("type", "1"), ("carrier", "1"), ("speed", "1000")):
            (self.interface / name).write_text(value + "\n")
        self.links = [{"ifname": "eth0", "addr_info": [{"local": ADDRESS}]}]
        self.sockets = ""
        self.mock("Path", return_value=root)
        self.mock("time")
        self.processes = self.mock("subprocess")
        self.processes.check_output.side_effect = self.output
        self.spawn = self.processes.Popen
        self.child = self.spawn.return_value
        self.child.poll.return_value = None

    def mock(self, name, **kwargs):
        replacement = patch.object(peer, name, **kwargs)
        self.addCleanup(replacement.stop)
        return replacement.start()

    def output(self, command, **kwargs):
        if command[0] == "/usr/sbin/ip":
            return json.dumps(self.links).encode()
        self.assertEqual(command, ["/usr/bin/ss", "-H", "-lnt", "sport = :5201"])
        self.assertTrue(kwargs["text"])
        return self.sockets

    def test_existing_listener_is_reused_even_with_start_permission(self):
        self.sockets = LISTENER
        for start in (False, True):
            self.assertEqual(peer.prepare(ADDRESS, start), {"state": "existing", "speed": 1000})
        self.spawn.assert_not_called()

    def test_inspection_never_binds_or_accepts_a_different_address(self):
        for address in ("0.0.0.0", "10.42.0.20", "*"):
            self.sockets = LISTENER.replace(ADDRESS, address)
            with self.subTest(address=address), self.assertRaises(ValueError):
                peer.prepare(ADDRESS, False)
        self.spawn.assert_not_called()

    def test_start_is_time_limited_bound_and_confirmed(self):
        self.child.poll.side_effect = lambda: setattr(self, "sockets", LISTENER)
        self.assertEqual(peer.prepare(ADDRESS, True), {"state": "started", "speed": 1000})
        null = self.processes.DEVNULL
        self.spawn.assert_called_once_with(
            ["/usr/bin/timeout", "-k", "5s", "600s", "/usr/bin/iperf3", "-s", "-4", "-B", ADDRESS],
            stdin=null, stdout=null, stderr=null, start_new_session=True, env={"PATH": "/usr/bin:/bin"})
        self.child.terminate.assert_not_called()

    def test_start_timeout_stops_child(self):
        with self.assertRaises(TimeoutError):
            peer.prepare(ADDRESS, True)
        self.child.terminate.assert_called_once_with()

    def test_early_exit_is_a_failure(self):
        self.child.poll.return_value = 1
        with self.assertRaises(RuntimeError):
            peer.prepare(ADDRESS, True)
        self.child.terminate.assert_not_called()

    def test_invalid_addresses_rejected_before_inspection(self):
        for address in ("127.0.0.1", "169.254.2.3", "172.32.0.1", "0.0.0.0", "::1", "not-an-ip"):
            with self.subTest(address=address), self.assertRaises(ValueError):
                peer.prepare(address, True)
        self.processes.check_output.assert_not_called()
        self.spawn.assert_not_called()

    def test_address_requires_unique_local_owner(self):
        for links in ([], self.links * 2):
            self.links = links
            with self.assertRaises(ValueError):
                peer.prepare(ADDRESS, True)
        self.spawn.assert_not_called()

    def test_wireless_virtual_non_ethernet_and_no_carrier_are_rejected(self):
        for field, value in (("wireless", ""), ("type", "772"), ("carrier", "0")):
            path = self.interface / field
            path.write_text(value)
            with self.subTest(field=field), self.assertRaises(ValueError):
                peer.prepare(ADDRESS, True)
            if field == "wireless":
                path.unlink()
            else:
                path.write_text("1")
        (self.interface / "device").rmdir()
        with self.assertRaises(ValueError):
            peer.prepare(ADDRESS, True)
        self.spawn.assert_not_called()
