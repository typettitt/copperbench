"""Physical Full scoring contract shared with the test-only Rust implementation."""
import json
from pathlib import Path
import unittest

from scripts import cable_speed


class FullScoringTests(unittest.TestCase):
    def test_shared_scoring(self):
        fixture = Path(__file__).parent / "e2e" / "scoring.json"
        cases = json.loads(fixture.read_text(encoding="utf-8"))
        self.assertTrue(cases)
        for case in cases:
            with self.subTest(case=case["name"]):
                row = dict(target_mbps=case["target"], peer_mbps=case.get("peer", ""),
                           upload_mbps=case["upload"], download_mbps=case["download"])
                reference = None
                if "reference" in case:
                    reference = {f"{key}_mbps": value for key, value in case["reference"].items()}
                cable_speed.set_thresholds(row, reference)
                self.assertEqual(row["upload_min_mbps"], case["up_min"])
                self.assertEqual(row["download_min_mbps"], case["down_min"])
                self.assertEqual(cable_speed.assess(row)[0], case["status"])
