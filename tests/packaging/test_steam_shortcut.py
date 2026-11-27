"""Tests for packaging/linux/steam_shortcut.py (run: python3 -m unittest discover tests/packaging)."""
import os
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "../../packaging/linux"))
import steam_shortcut as ss  # noqa: E402


class SteamShortcutTests(unittest.TestCase):
    def test_round_trip(self):
        root = {"shortcuts": {"0": {"AppName": "Other", "appid": -5, "tags": {"0": "x"}}}}
        self.assertEqual(ss.parse(ss.dump(root)), root)

    def test_appid_is_high_bit_signed(self):
        appid = ss.shortcut_appid('"/x/nexusos"', "NexusOS")
        self.assertLess(appid, 0)
        self.assertEqual(struct.pack("<i", appid)[3] & 0x80, 0x80)

    def test_add_keeps_other_shortcuts_and_is_idempotent(self):
        root = {"shortcuts": {"0": {"AppName": "Other"}}}
        entry = ss.make_entry("/home/u/.local/bin/nexusos", "", "/home/u/.local/bin")
        once, changed = ss.apply(root, "add", entry)
        twice, _ = ss.apply(once, "add", entry)
        names = [v["AppName"] for v in twice["shortcuts"].values()]
        self.assertTrue(changed)
        self.assertEqual(names, ["Other", "NexusOS"])

    def test_remove(self):
        entry = ss.make_entry("/x", "", "/")
        root, _ = ss.apply({"shortcuts": {"0": {"AppName": "Other"}}}, "add", entry)
        removed, changed = ss.apply(root, "remove", None)
        self.assertTrue(changed)
        self.assertEqual([v["AppName"] for v in removed["shortcuts"].values()], ["Other"])
        _, changed = ss.apply(removed, "remove", None)
        self.assertFalse(changed)

    def test_cli_writes_backup_and_file(self):
        with tempfile.TemporaryDirectory() as d:
            cfg = os.path.join(d, "userdata", "1234", "config")
            os.makedirs(cfg)
            path = os.path.join(cfg, "shortcuts.vdf")
            with open(path, "wb") as f:
                f.write(ss.dump({"shortcuts": {"0": {"AppName": "Other"}}}))
            self.assertEqual(ss.main(["add", "--exe", "/opt/nexusos", "--steam-root", d, "--force"]), 0)
            data = ss.parse(open(path, "rb").read())
            self.assertEqual(len(data["shortcuts"]), 2)
            self.assertTrue(any(n.startswith("shortcuts.vdf.nexusos-backup") for n in os.listdir(cfg)))
            self.assertEqual(ss.main(["remove", "--steam-root", d, "--force"]), 0)
            data = ss.parse(open(path, "rb").read())
            self.assertEqual(len(data["shortcuts"]), 1)


if __name__ == "__main__":
    unittest.main()
