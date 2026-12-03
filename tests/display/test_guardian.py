"""Exercise the real guardian process with a simulated KScreen executable.

Run after building the exact Linux binary with NEXUSOS_TEST_BINARY set. No real
display server, root access, account or network is used.
"""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time
import unittest


@unittest.skipUnless(sys.platform == "linux" and os.environ.get("NEXUSOS_TEST_BINARY"),
                     "requires the explicitly selected Linux build")
class Guardian(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        root = Path(self.directory.name)
        self.state = root / "state.json"
        self.state.write_text(json.dumps({"outputs": [{"id": 1, "name": "eDP-1",
            "connected": True, "enabled": True, "currentModeId": "1", "modes": [
                {"id": "1", "size": {"width": 1920, "height": 1080}, "refreshRate": 120.0},
                {"id": "2", "size": {"width": 1920, "height": 1080}, "refreshRate": 60.0}]}]}))
        doctor = root / "kscreen-doctor"
        doctor.write_text("#!" + sys.executable + "\n" + r'''
import json, os, re, sys
from pathlib import Path
p = Path(os.environ["NEXUSOS_FAKE_DISPLAY"])
data = json.loads(p.read_text())
if sys.argv[1:] == ["--json"]:
    print(json.dumps(data))
else:
    m = re.fullmatch(r"output\.1\.mode\.([12])", sys.argv[1] if len(sys.argv) == 2 else "")
    if not m: sys.exit(9)
    data["outputs"][0]["currentModeId"] = m[1]
    temp = p.with_suffix(".new")
    temp.write_text(json.dumps(data)); temp.replace(p)
    if os.environ.get("NEXUSOS_FAKE_PARTIAL_FAILURE") and m[1] == "2": sys.exit(1)
''')
        doctor.chmod(0o700)
        self.env = dict(os.environ, PATH=str(root) + os.pathsep + os.environ["PATH"],
                        XDG_CURRENT_DESKTOP="KDE", NEXUSOS_FAKE_DISPLAY=str(self.state))
        for key in ("GAMESCOPE_WAYLAND_DISPLAY", "GAMESCOPE_DISPLAY", "SteamDeck"):
            self.env.pop(key, None)
        self.binary = str(Path(os.environ["NEXUSOS_TEST_BINARY"]).resolve())
        self.plan = {"output": 1,
            "before": {"id": "1", "width": 1920, "height": 1080, "millihz": 120000},
            "after": {"id": "2", "width": 1920, "height": 1080, "millihz": 60000}}

    def mode(self):
        return json.loads(self.state.read_text())["outputs"][0]["currentModeId"]

    def wait_mode(self, expected, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if self.mode() == expected:
                return
            time.sleep(0.02)
        self.fail(f"mode did not become {expected}: {self.mode()}")

    def start(self, extra=b""):
        process = subprocess.Popen([self.binary, "--display-refresh-guardian"],
            env=self.env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        self.addCleanup(self.stop, process)
        process.stdin.write(json.dumps(self.plan).encode() + b"\n" + extra)
        process.stdin.flush()
        return process

    @staticmethod
    def stop(process):
        if process.stdin and not process.stdin.closed:
            process.stdin.close()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill(); process.wait(timeout=2)
        if process.stderr:
            process.stderr.close()

    def test_eof_restores_previous_mode(self):
        p = self.start()
        self.wait_mode("2")
        p.stdin.close()
        self.assertEqual(p.wait(timeout=8), 0)
        self.wait_mode("1")

    def test_timeout_with_partial_command_cannot_hold_the_mode(self):
        p = self.start(extra=b"conf")
        self.wait_mode("2")
        self.assertEqual(p.wait(timeout=20), 0)
        self.wait_mode("1")

    def test_confirmation_keeps_only_until_parent_pipe_closes(self):
        # Send both lines at once: a buffered reader must not hide confirmation
        # from a poll on stdin and accidentally trigger the preview timeout.
        p = self.start(extra=b"confirm\n")
        self.wait_mode("2")
        time.sleep(15.5)
        self.assertIsNone(p.poll())
        self.assertEqual(self.mode(), "2")
        p.stdin.close()
        self.assertEqual(p.wait(timeout=8), 0)
        self.wait_mode("1")

    def test_parent_crash_still_rolls_back(self):
        code = r'''
import json, os, signal, subprocess, sys, time
from pathlib import Path
p = subprocess.Popen([sys.argv[1], "--display-refresh-guardian"], stdin=subprocess.PIPE,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
p.stdin.write(sys.argv[2].encode() + b"\n"); p.stdin.flush()
deadline = time.monotonic() + 5
while time.monotonic() < deadline:
    if json.loads(Path(os.environ["NEXUSOS_FAKE_DISPLAY"]).read_text())["outputs"][0]["currentModeId"] == "2":
        os.kill(os.getpid(), signal.SIGKILL)
    time.sleep(.02)
raise SystemExit(5)
'''
        parent = subprocess.Popen([sys.executable, "-c", code, self.binary, json.dumps(self.plan)], env=self.env)
        self.assertEqual(parent.wait(timeout=8), -signal.SIGKILL)
        self.wait_mode("1", timeout=8)

    def test_partial_apply_failure_restores_and_stale_plan_does_not_undo_external_change(self):
        self.env["NEXUSOS_FAKE_PARTIAL_FAILURE"] = "1"
        p = self.start()
        p.stdin.close()
        self.assertNotEqual(p.wait(timeout=8), 0)
        self.assertEqual(self.mode(), "1")
        self.env.pop("NEXUSOS_FAKE_PARTIAL_FAILURE")
        data = json.loads(self.state.read_text()); data["outputs"][0]["currentModeId"] = "2"
        self.state.write_text(json.dumps(data))
        p = self.start()
        p.stdin.close()
        self.assertNotEqual(p.wait(timeout=8), 0)
        self.assertEqual(self.mode(), "2")


if __name__ == "__main__":
    unittest.main()
