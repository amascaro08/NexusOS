#!/usr/bin/env python3
# NexusOS — GPL-3.0-only. Independent, user-local recovery; no main binary required.
"""Installed as `nexusos-recovery`. No credentials are read or erased."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import time

MAX_IMAGE = 256 * 1024 * 1024


def ordinary(path, executable=False):
    try:
        mode = path.lstat().st_mode
        return stat.S_ISREG(mode) and (not executable or mode & 0o111 != 0)
    except OSError:
        return False


def digest(path):
    if not ordinary(path) or path.stat().st_size > MAX_IMAGE:
        raise ValueError("AppImage is missing, linked or too large")
    value = hashlib.sha256()
    count = 0
    with path.open('rb') as source:
        while chunk := source.read(65536):
            count += len(chunk)
            if count > MAX_IMAGE:
                raise ValueError("AppImage exceeds 256 MiB")
            value.update(chunk)
    return value.hexdigest()


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | getattr(os, 'O_DIRECTORY', 0))
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def atomic_bytes(path, data, mode=0o600):
    fd, name = tempfile.mkstemp(prefix='.nexusos-stage-', dir=path.parent)
    tmp = Path(name)
    try:
        with os.fdopen(fd, 'wb') as stream:
            os.fchmod(stream.fileno(), mode)
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(tmp, path)
        sync_dir(path.parent)
    finally:
        tmp.unlink(missing_ok=True)


class Recovery:
    def __init__(self, home=None, environ=None):
        env = os.environ if environ is None else environ
        self.home = Path(home or env.get('HOME', str(Path.home())))
        self.data = Path(env.get('XDG_DATA_HOME') or self.home / '.local/share') / 'nexusos'
        self.config = Path(env.get('XDG_CONFIG_HOME') or self.home / '.config') / 'nexusos'
        self.target = self.data / 'app/NexusOS.AppImage'
        self.previous = Path(str(self.target) + '.previous')
        self.pending = Path(str(self.target) + '.pending')
        self.failures = Path(str(self.target) + '.pending.failures')

    def marker(self):
        if not ordinary(self.pending) or self.pending.stat().st_size != 65:
            return None
        with self.pending.open('rb') as source:
            data = source.read(66)
        if len(data) != 65 or data[-1:] != b'\n' or any(c not in b'0123456789abcdef' for c in data[:64]):
            return None
        return data[:64].decode('ascii')

    def status(self):
        return {'current_available': ordinary(self.target, True),
                'previous_available': ordinary(self.previous, True),
                'startup_check_pending': self.pending.exists() or self.pending.is_symlink(),
                'pending_marker_valid': self.marker() is not None,
                'gaming_mode_safe_mode': (self.config / 'session-safe-mode').is_file()}

    def clear_pending(self):
        self.pending.unlink(missing_ok=True)
        self.failures.unlink(missing_ok=True)
        sync_dir(self.target.parent)

    def restore(self):
        if not ordinary(self.previous, True):
            raise ValueError("No executable ordinary previous AppImage is retained")
        if self.target.exists() and not ordinary(self.target):
            raise ValueError("Current AppImage is linked or not a regular file; inspect it manually")
        if ordinary(self.target) and self.target.samefile(self.previous):
            self.clear_pending()
            return
        fd, name = tempfile.mkstemp(prefix='.nexusos-stage-', dir=self.target.parent)
        os.close(fd)
        tmp = Path(name)
        try:
            tmp.unlink()
            os.link(self.previous, tmp, follow_symlinks=False)
            if not ordinary(tmp, True):
                raise ValueError("Previous AppImage changed during recovery")
            os.replace(tmp, self.target)
            sync_dir(self.target.parent)
            self.clear_pending()
        finally:
            tmp.unlink(missing_ok=True)

    def supports_health(self, source):
        try:
            result = subprocess.run([str(source), '--version'], env=dict(os.environ, APPIMAGE_EXTRACT_AND_RUN='1'), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=30, check=True)
            match = re.fullmatch(rb'nexusos\s+(\d+)\.(\d+)\.(\d+)\s*', result.stdout, re.I)
            return match is not None and tuple(map(int, match.groups())) >= (0, 4, 0)
        except (OSError, subprocess.SubprocessError):
            return False

    def install(self, source, health_supported=None):
        source = Path(source)
        self.target.parent.mkdir(parents=True, exist_ok=True)
        expected = digest(source)
        if ordinary(self.target) and source.samefile(self.target):
            if health_supported is None:
                health_supported = self.supports_health(source)
            # Installer/helper refresh after Rust's atomic replacement. Old clients
            # may have replaced the image without creating the new health marker.
            if ordinary(self.previous, True) and not source.samefile(self.previous) and not self.pending.exists() and health_supported:
                atomic_bytes(self.pending, (expected + '\n').encode())
            return
        if self.target.exists() and not ordinary(self.target):
            raise ValueError("Refusing to replace a linked or non-file current AppImage")
        if self.pending.exists() or self.pending.is_symlink():
            raise ValueError("Restart the pending update successfully or recover before installing again")
        old = self.target.stat() if ordinary(self.target) else None
        required = source.stat().st_size + (old.st_size if old else 0) + 4 * 1024 * 1024
        if shutil.disk_usage(self.target.parent).free < required:
            raise ValueError("Not enough free space for the candidate and previous copy")
        fd, name = tempfile.mkstemp(prefix='.nexusos-stage-', dir=self.target.parent)
        tmp = Path(name)
        try:
            with os.fdopen(fd, 'wb') as output, source.open('rb') as image:
                count = 0
                while chunk := image.read(65536):
                    count += len(chunk)
                    if count > MAX_IMAGE:
                        raise ValueError("AppImage grew beyond 256 MiB; current version preserved")
                    output.write(chunk)
                os.fchmod(output.fileno(), 0o755)
                output.flush()
                os.fsync(output.fileno())
            if digest(tmp) != expected:
                raise ValueError("AppImage changed while staging; current version preserved")
            if health_supported is None:
                health_supported = self.supports_health(tmp)
            if old:
                current = self.target.lstat()
                if not stat.S_ISREG(current.st_mode) or (current.st_dev, current.st_ino, current.st_mtime_ns, current.st_size) != (old.st_dev, old.st_ino, old.st_mtime_ns, old.st_size):
                    raise ValueError("Current AppImage changed; restart the installation")
                backup = Path(str(tmp) + '.previous')
                try:
                    os.link(self.target, backup, follow_symlinks=False)
                    os.replace(backup, self.previous)
                finally:
                    backup.unlink(missing_ok=True)
                if health_supported:
                    atomic_bytes(self.pending, (expected + '\n').encode())
                sync_dir(self.target.parent)
            os.replace(tmp, self.target)
            sync_dir(self.target.parent)
        finally:
            tmp.unlink(missing_ok=True)

    def startup_failed(self, now=None):
        """Return True only after a successful automatic rollback (two failures)."""
        marker = self.marker()
        if marker is None or not ordinary(self.previous, True):
            return False
        now = time.time() if now is None else now
        history = {}
        if ordinary(self.failures) and self.failures.stat().st_size <= 512:
            try:
                with self.failures.open('rb') as stream:
                    history = json.loads(stream.read(513))
            except (OSError, ValueError):
                pass
        count = 1
        if isinstance(history, dict) and history.get('hash') == marker:
            last = history.get('last')
            if isinstance(last, (int, float)) and 0 <= now - last <= 180:
                previous = history.get('count')
                if isinstance(previous, int) and previous == 1:
                    count = 2
        atomic_bytes(self.failures, json.dumps({'hash': marker, 'count': count, 'last': now}).encode())
        if count < 2:
            return False
        self.restore()
        return True

    def reset_settings(self):
        path = self.config / 'settings.json'
        if not ordinary(path):
            raise ValueError("No ordinary settings file is present; authentication remains unchanged")
        backup = self.config / f'settings.recovery-{time.time_ns()}.json'
        os.rename(path, backup)
        sync_dir(self.config)
        return backup

    def export(self):
        # The native sanitizer is unavailable if the application is broken. Export
        # truthful recovery metadata only, never raw potentially sensitive logs.
        folder = self.data / 'recovery'
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / f'recovery-{time.time_ns()}.json'
        atomic_bytes(path, json.dumps({'format': 1, 'kind': 'recovery-metadata-only', 'created_unix': int(time.time()), 'status': self.status(), 'raw_logs_included': False}, indent=2).encode())
        return path


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('command', choices=['api-version', 'status', 'install', 'previous', 'restore-previous', 'startup-failed', 'reset-settings', 'export-diagnostics', 'clean-staging', 'disable-session', 'steam-once', 'desktop', 'uninstall'])
    parser.add_argument('args', nargs=argparse.REMAINDER)
    options = parser.parse_args(argv)
    if os.geteuid() == 0 and os.environ.get('NEXUSOS_ALLOW_ROOT') != '1':
        parser.error('run recovery as your normal desktop user')
    recovery = Recovery()
    try:
        if options.command == 'api-version':
            print('1')
        elif options.command == 'status':
            print(json.dumps(recovery.status(), indent=2))
        elif options.command == 'install':
            if len(options.args) != 1:
                raise ValueError('install requires exactly one explicit AppImage source')
            recovery.install(options.args[0])
        elif options.command == 'restore-previous':
            recovery.restore()
            print('Previous AppImage restored. Restart NexusOS. Settings and authentication preserved.')
        elif options.command == 'startup-failed':
            return 10 if recovery.startup_failed() else 0
        elif options.command == 'previous':
            if not ordinary(recovery.previous, True):
                raise ValueError('No executable ordinary previous AppImage is retained')
            env = dict(os.environ, NEXUSOS_RECOVERY='1')
            args = options.args[1:] if options.args[:1] == ['--'] else options.args
            prefix = [] if shutil.which('fusermount3') or shutil.which('fusermount') else ['--appimage-extract-and-run']
            with tempfile.TemporaryDirectory(prefix='nexusos-recovery-') as folder:
                candidate = Path(folder) / 'NexusOS.AppImage'
                shutil.copyfile(recovery.previous, candidate)
                candidate.chmod(0o700)
                return subprocess.run([str(candidate), *prefix, *args], env=env, check=False).returncode
        elif options.command == 'reset-settings':
            print(f'Settings moved to {recovery.reset_settings()}. Authentication was not changed. Close NexusOS before resetting.')
        elif options.command == 'export-diagnostics':
            print(f'Recovery metadata saved to {recovery.export()}. Raw logs and credentials are excluded.')
        elif options.command == 'clean-staging':
            if not recovery.target.parent.is_dir():
                return 0
            candidates = [Path(str(recovery.target) + suffix) for suffix in ['.new', '.previous.new', '.pending.new']]
            with os.scandir(recovery.target.parent) as entries:
                for index, entry in enumerate(entries):
                    if index >= 128:
                        break
                    if re.fullmatch(r'\.nexusos-stage-[A-Za-z0-9_.-]+|\.download-[A-Za-z0-9]{6}', entry.name):
                        candidates.append(Path(entry.path))
            removed = 0
            for path in candidates:
                if ordinary(path) or path.is_symlink():
                    path.unlink()
                    removed += 1
            print(f'Removed {removed} staging entries. Close NexusOS before using this action.')
        elif options.command in ['disable-session', 'steam-once', 'uninstall']:
            installer = Path(__file__).with_name('nexusos-install.sh')
            subprocess.run(['bash', str(installer), options.command], check=True)
        elif options.command == 'desktop':
            program = shutil.which('steamosctl')
            if program:
                subprocess.run([program, 'switch-to-desktop-mode'], check=True)
            else:
                program = shutil.which('steamos-session-select')
                if not program:
                    raise ValueError('No supported Desktop Mode switcher is available')
                subprocess.run([program, 'plasma'], check=True)
        return 0
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        print(f'Recovery failed: {error}', file=sys.stderr)
        return 1


if __name__ == '__main__':
    sys.exit(main())
