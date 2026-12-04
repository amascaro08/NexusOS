"""Independent recovery: isolated user directories, no Xbox or host changes."""
import importlib.util
import json
import os
from pathlib import Path
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parents[2] / 'packaging/linux/nexusos-recovery.py'
spec = importlib.util.spec_from_file_location('nexusos_recovery', SOURCE)
recovery = importlib.util.module_from_spec(spec)
spec.loader.exec_module(recovery)


class RecoveryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.r = recovery.Recovery(self.home, {})
        self.r.target.parent.mkdir(parents=True)

    def image(self, name, version='0.4.0'):
        path = self.home / name
        path.write_text(f'#!/bin/sh\nif [ "$1" = "--version" ]; then echo "nexusos {version}"; exit 0; fi\nexit 0\n')
        path.chmod(0o700)
        return path

    def installed(self):
        old = self.image('old', '0.3.6')
        self.r.install(old, health_supported=False)
        candidate = self.image('new', '0.4.0')
        self.r.install(candidate, health_supported=True)
        return old.read_bytes(), candidate.read_bytes()

    def test_install_retains_current_copy_and_blocks_unacknowledged_update(self):
        old, candidate = self.installed()
        self.assertEqual(self.r.previous.read_bytes(), old)
        self.assertEqual(self.r.target.read_bytes(), candidate)
        self.assertEqual(self.r.marker(), recovery.digest(self.r.target))
        with self.assertRaises(ValueError):
            self.r.install(self.image('third'), health_supported=True)
        self.assertEqual(self.r.previous.read_bytes(), old)
        self.r.install(self.r.target, health_supported=True)  # helper refresh only
        self.assertEqual(self.r.previous.read_bytes(), old)

    def test_two_early_failures_restore_previous_once_without_touching_credentials(self):
        old, _ = self.installed()
        self.r.config.mkdir(parents=True)
        auth = self.r.config / 'auth.json'
        auth.write_text('private fixture, never exported')
        self.assertFalse(self.r.startup_failed(now=1000))
        self.assertTrue(self.r.startup_failed(now=1010))
        self.assertEqual(self.r.target.read_bytes(), old)
        self.assertEqual(self.r.previous.read_bytes(), old)
        self.assertFalse(self.r.pending.exists())
        self.assertFalse(self.r.startup_failed(now=1020))
        self.assertEqual(auth.read_text(), 'private fixture, never exported')

    def test_old_or_malformed_failure_counters_do_not_trigger_early_rollback(self):
        self.installed()
        self.assertFalse(self.r.startup_failed(now=1000))
        self.assertFalse(self.r.startup_failed(now=1200))
        self.r.failures.write_text('{broken')
        self.assertFalse(self.r.startup_failed(now=1210))
        self.assertTrue(self.r.pending.exists())

    def test_changed_candidate_hash_cannot_reuse_old_failure_count(self):
        self.installed()
        self.assertFalse(self.r.startup_failed(now=1000))
        self.r.pending.write_text('0' * 64 + '\n')
        self.assertFalse(self.r.startup_failed(now=1010))
        self.assertTrue(self.r.pending.exists())

    def test_legacy_candidates_retain_previous_without_an_impossible_health_check(self):
        self.r.install(self.image('new'), health_supported=False)
        self.r.install(self.image('legacy', '0.3.6'))
        self.assertTrue(self.r.previous.exists())
        self.assertFalse(self.r.pending.exists())
        self.assertFalse(self.r.startup_failed(now=1000))

    def test_reset_only_moves_settings_and_keeps_authentication_and_history(self):
        self.r.config.mkdir(parents=True)
        settings = self.r.config / 'settings.json'
        settings.write_text('{"nexus":{"powerMode":"adaptive"}}')
        for name in ['auth.json', 'github-reporting-token', 'observations.json']:
            (self.r.config / name).write_text('preserve')
        backup = self.r.reset_settings()
        self.assertTrue(backup.exists())
        self.assertFalse(settings.exists())
        for name in ['auth.json', 'github-reporting-token', 'observations.json']:
            self.assertEqual((self.r.config / name).read_text(), 'preserve')

    def test_metadata_export_contains_no_raw_logs_or_credentials(self):
        self.r.data.mkdir(parents=True, exist_ok=True)
        (self.r.data / 'nexusos.log').write_text('Authorization: secret-fixture')
        path = self.r.export()
        exported = path.read_text()
        self.assertNotIn('secret-fixture', exported)
        self.assertEqual(json.loads(exported)['raw_logs_included'], False)
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)

    @unittest.skipUnless(hasattr(os, 'symlink'), 'symlinks unavailable')
    def test_linked_previous_settings_or_staging_do_not_affect_external_files(self):
        victim = self.home / 'private'
        victim.write_text('keep')
        victim.chmod(0o700)
        self.r.previous.symlink_to(victim)
        with self.assertRaises(ValueError):
            self.r.restore()
        self.r.config.mkdir(parents=True)
        (self.r.config / 'settings.json').symlink_to(victim)
        with self.assertRaises(ValueError):
            self.r.reset_settings()
        self.assertEqual(victim.read_text(), 'keep')

    def test_restore_can_be_repeated_without_stranding_a_staging_link(self):
        old, _ = self.installed()
        self.r.restore()
        self.r.restore()
        self.assertEqual(self.r.target.read_bytes(), old)
        self.assertEqual(list(self.r.target.parent.glob('.nexusos-stage-*')), [])
        self.r.install(self.image('next'), health_supported=True)
        self.assertEqual(list(self.r.target.parent.glob('.nexusos-stage-*')), [])

    def test_version_probe_is_not_permission_to_assume_legacy_health_support(self):
        self.assertTrue(self.r.supports_health(self.image('latest')))
        self.assertFalse(self.r.supports_health(self.image('legacy', '0.3.6')))
        self.assertFalse(self.r.supports_health(self.home / 'missing'))



class LauncherTests(unittest.TestCase):
    def setUp(self):
        import shutil
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name) / 'home with spaces'
        self.home.mkdir()
        self.r = recovery.Recovery(self.home, {})
        self.r.target.parent.mkdir(parents=True)
        self.r.previous.write_text('#!/bin/sh\necho previous-started\nexit 0\n')
        self.r.previous.chmod(0o700)
        self.r.target.write_text('#!/bin/sh\n[ "$1" = "--appimage-extract-and-run" ] && shift\n[ "$1" = "--diagnose" ] && exit 9\nexit 7\n')
        self.r.target.chmod(0o700)
        self.r.pending.write_text(recovery.digest(self.r.target) + '\n')
        helper = self.home / 'recovery.py'
        shutil.copyfile(SOURCE, helper)
        source = SOURCE.with_name('nexusos-install.sh').read_text()
        body = source.split("cat <<'LAUNCHER_BODY'\n", 1)[1].split('\nLAUNCHER_BODY', 1)[0]
        import shlex
        self.launcher = self.home / 'launcher'
        self.launcher.write_text('#!/bin/bash\nAPPIMAGE=' + shlex.quote(str(self.r.target)) + '\nRECOVERY=' + shlex.quote(str(helper)) + '\n' + body)
        self.launcher.chmod(0o700)
        self.env = dict(os.environ, HOME=str(self.home), NEXUSOS_ALLOW_ROOT='1')
        for key in ['XDG_DATA_HOME', 'XDG_CONFIG_HOME', 'XDG_STATE_HOME', 'NEXUSOS_LAUNCH_SUPERVISED', 'APPIMAGE']:
            self.env.pop(key, None)

    def run_launcher(self, *args):
        import subprocess
        return subprocess.run(['bash', str(self.launcher), *args], env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=5, check=False)

    def test_supervisor_restores_after_two_failures_and_retries_once(self):
        self.assertEqual(self.run_launcher().returncode, 7)
        result = self.run_launcher()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(b'previous-started', result.stdout)
        self.assertFalse(self.r.pending.exists())
        self.assertEqual(self.r.target.read_bytes(), self.r.previous.read_bytes())

    def test_diagnostic_exits_and_exec_restarts_do_not_count_as_an_extra_failure(self):
        self.assertEqual(self.run_launcher('--diagnose').returncode, 9)
        self.assertFalse(self.r.failures.exists())
        self.env['NEXUSOS_LAUNCH_SUPERVISED'] = '1'
        self.assertEqual(self.run_launcher().returncode, 7)
        self.assertFalse(self.r.failures.exists())

    def test_an_unhealthy_previous_copy_does_not_create_an_infinite_retry_loop(self):
        self.r.previous.write_text('#!/bin/sh\necho previous-failed\nexit 6\n')
        self.assertEqual(self.run_launcher().returncode, 7)
        result = self.run_launcher()
        self.assertEqual(result.returncode, 6)
        self.assertEqual(result.stdout.count(b'previous-failed'), 1)
        self.assertFalse(self.r.pending.exists())


if __name__ == '__main__':
    unittest.main()
