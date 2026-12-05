"""The capture feature must not broaden Flatpak access to home or all Pictures."""
from pathlib import Path
import unittest

ROOT = Path(__file__).resolve().parents[2]


class CapturePermissions(unittest.TestCase):
    def test_capture_permission_is_scoped_to_the_application_folder(self):
        manifest = (ROOT / "packaging/flatpak/io.github.amascaro08.NexusOS.yml").read_text()
        permissions = [line.strip().removeprefix("- --filesystem=")
                       for line in manifest.splitlines()
                       if line.strip().startswith("- --filesystem=")]
        self.assertIn("xdg-pictures/NexusOS:create", permissions)
        for value in permissions:
            path = value.split(":", 1)[0]
            self.assertNotIn(path, {"home", "host", "host-root", "xdg-pictures", "~", "/"})


if __name__ == "__main__":
    unittest.main()
