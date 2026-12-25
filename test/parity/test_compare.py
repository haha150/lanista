"""Regression checks for the offline capture comparator."""
import json
import tempfile
import unittest
from pathlib import Path

from compare import Pairs, Run, differences, several_machines


class CompareTest(unittest.TestCase):
    def capture(self, suffix):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        path = Path(folder.name)
        row = {"id": "record", "icon": f"icon_{suffix}.png"}
        (path / "database.json").write_text(json.dumps({"templates": {"rows": [row]}}))
        (path / "ids.json").write_text('{"record":"templates:debian"}')
        return Run(str(path))

    def test_attachment_references(self):
        a = self.capture("0123456789")
        b = self.capture("abcdefghij")
        icon = a.text("/files/icon_0123456789.png.attrs")
        self.assertEqual(icon, b.text("/files/icon_abcdefghij.png.attrs"))
        self.assertNotEqual(icon, b.text("/files/icon_unlinked01.png.attrs"))
        self.assertNotEqual(icon, b.text("/files/icon_abcdefghij.png"))

    def test_log_status_and_orphans_are_not_discarded(self):
        a = self.capture("0123456789")
        b = self.capture("abcdefghij")
        log = "build_2026_12_24_t11_32_31_kypgvdad3a.6-12-24T11-32-31.log"
        other = "build_2026_12_25_t12_40_09_mr4ad9q7cf.6-12-25T12-40-09.log"
        self.assertEqual(a.text(log), b.text(other))
        left = a.value({"status": "aborted", log: "content"})
        right = b.value({"status": "failure", other: "content", other + ".attrs": "metadata"})
        self.assertEqual(len(list(differences(left, right, Pairs()))), 2)

    def test_random_references_must_still_match(self):
        run = self.capture("0123456789")
        token = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
        ref = run.text("/guacamole/?ticket=" + token)
        self.assertIn(run.text(token), ref)
        self.assertNotEqual(run.text(token), run.text(token[::-1]))

    def test_only_environment_block_is_unordered(self):
        run = self.capture("0123456789")
        a = "Environment variables:\nA=one\nB=two\n\nError:\nfailed"
        b = "Environment variables:\nB=two\nA=one\n\nError:\nfailed"
        self.assertEqual(run.text(a), run.text(b))
        self.assertNotEqual(run.text(a), run.text(b.replace("two", "three")))
        self.assertNotEqual(run.text(a), run.text(b.replace("failed", "timeout")))

    def test_power_order_only_commutes_for_distinct_targets(self):
        step = "alice PUT /api/v2/range/poweron?rangeID=ALPHA"
        first = {"method": "POST", "path": "/nodes/pve/qemu/100/status/start"}
        second = {"method": "POST", "path": "/nodes/pve/qemu/101/status/start"}
        self.assertTrue(several_machines(step, [first, second]))
        self.assertFalse(several_machines(step, [first, dict(second, path="/pools")]))
        self.assertFalse(several_machines(step.replace("poweron", "config"), [first, second]))

    def test_times(self):
        run = self.capture("0123456789")
        record = run.text("2026-12-24 11:32:31.250Z")
        self.assertEqual(record, run.text("2026-12-25 01:02:03.004Z"))
        self.assertNotEqual(record, run.text("2026-12-24 11:32:31.25Z"))
        self.assertNotEqual(record, run.text("2026-12-24T11:32:31.250Z"))
        self.assertEqual(run.text("2026-12-24T11:32:31.25Z"), run.text("2026-12-24T11:32:31.251Z"))
        self.assertNotEqual(run.text("2026-12-24T11:32:31.25Z"), run.text("2026-12-24T11:32:31.251234567Z"))
        run.value([{"a": "2026-12-24T11:32:31Z", "b": "2026-12-24T11:32:31.2Z"}] * 3)
        self.assertEqual(run.precision(), {"a": "seconds", "b": "parts of seconds"})

    def test_random_values_stay_in_their_places(self):
        a, b = self.capture("0123456789"), self.capture("abcdefghij")
        one, two, three, four = ("%s0aB" % c * 10 for c in "abcd")
        left = a.value({"key": one, "used": [one, two]})
        self.assertEqual(list(differences(left, b.value({"key": three, "used": [three, four]}), Pairs())), [])
        self.assertEqual(len(list(differences(left, b.value({"key": three, "used": [four, three]}), Pairs()))), 2)

    def test_names_are_not_random(self):
        run = self.capture("0123456789")
        for name in ("win2022-server-x64-standard-template", "ALPHA-router-debian13-x64-with-more", "PVEDatastoreAdmin"):
            self.assertEqual(run.text(name), name)


if __name__ == "__main__":
    unittest.main()
