"""Release instructions must belong to the release actually being built."""
import importlib.util
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("release_notes", ROOT / "scripts/check-release-notes.py")
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)

VALID = """### Test on the ROG Ally
- Compare the same game and network with the previous release and save diagnostics.
### Risks and rollback
- Reinstall the previous AppImage if playback regresses; preserve settings and logs.
"""


class ReleaseNotesTests(unittest.TestCase):
    def test_only_current_version_instructions_are_accepted(self):
        text = "## 0.1.38\nA change without instructions.\n## 0.1.37\n" + VALID
        with self.assertRaises(ValueError):
            checker.validate(text, "0.1.38")
        self.assertEqual(checker.validate(text, "0.1.37"), VALID)
        with self.assertRaises(ValueError):
            checker.validate(text, "0.1.3")

    def test_empty_or_missing_recovery_instructions_fail(self):
        for text in ("## 0.1.37\n### Test on the ROG Ally\n### Risks and rollback\n",
                     "## 0.1.37\n" + VALID.split("### Risks and rollback")[0]):
            with self.assertRaises(ValueError):
                checker.validate(text, "0.1.37")

    def test_checked_in_current_release_has_instructions(self):
        import re
        version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
        checker.validate((ROOT / "CHANGELOG.md").read_text(), version)
