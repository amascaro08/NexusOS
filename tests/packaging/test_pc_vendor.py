"""Pin the native transport sources and required licence payloads without a build."""
import hashlib
import json
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
VENDOR = ROOT / "vendor/moonlight-common-c"


class NativeSourceTests(unittest.TestCase):
    def test_inventory_hashes_and_licences(self):
        metadata = json.loads((VENDOR / "NEXUSOS_VENDOR.json").read_text())
        self.assertEqual(metadata["commits"], {
            "core": "f007641bd148a0d2f3b611178f4f606facb9156b",
            "enet": "dc2b340ad5014bdda041b331a118410569475e04",
            "nanors": "5438d0e7a3740edd3986b3d844a0988113bfa228",
        })
        expected = {}
        for line in (VENDOR / "SOURCE_SHA256SUMS").read_text().splitlines():
            digest, name = line.split("  ", 1)
            self.assertNotIn(name, expected)
            self.assertFalse(Path(name).is_absolute())
            self.assertNotIn("..", Path(name).parts)
            expected[name] = digest
        files = {str(p.relative_to(VENDOR)): p for p in VENDOR.rglob("*") if p.is_file()}
        for name in ["NEXUSOS_VENDOR.json", "SOURCE_SHA256SUMS"]:
            files.pop(name)
        self.assertEqual(set(files), set(expected))
        for name, path in files.items():
            self.assertFalse(path.is_symlink())
            self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(), expected[name], name)
        for name in ["LICENSE.txt", "enet/LICENSE", "nanors/LICENSE"]:
            self.assertIn(name, expected)


if __name__ == "__main__":
    unittest.main()
