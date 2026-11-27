#!/usr/bin/env python3
"""Add or remove NexusOS as a non-Steam game in Steam's shortcuts.vdf.

Steam keeps non-Steam shortcuts per user in
``<steam>/userdata/<id>/config/shortcuts.vdf`` (binary VDF). This helper:

* refuses to run while Steam is running (Steam would overwrite the file on exit),
* backs the file up next to itself before changing it,
* only ever adds/removes the entry whose ``AppName`` is ``NexusOS``.

Usage: steam_shortcut.py add|remove|status --exe PATH [--icon PATH] [--steam-root DIR]
"""

import argparse
import binascii
import glob
import os
import shutil
import struct
import subprocess
import sys
import time

APP_NAME = "NexusOS"

# Binary VDF type bytes.
T_MAP, T_STR, T_INT, T_END = 0x00, 0x01, 0x02, 0x08


def _read_cstr(data, i):
    end = data.index(b"\x00", i)
    return data[i:end].decode("utf-8", "replace"), end + 1


def parse(data):
    """Parses binary VDF into nested dicts (ints stay ints, strings stay str)."""

    def parse_map(i):
        out = {}
        while True:
            t = data[i]
            i += 1
            if t == T_END:
                return out, i
            key, i = _read_cstr(data, i)
            if t == T_MAP:
                out[key], i = parse_map(i)
            elif t == T_STR:
                out[key], i = _read_cstr(data, i)
            elif t == T_INT:
                out[key] = struct.unpack_from("<i", data, i)[0]
                i += 4
            else:
                raise ValueError(f"unsupported VDF type {t:#x} at {i - 1}")

    if not data:
        return {}
    root, _ = parse_map(0)
    return root


def dump(obj):
    """Serialises nested dicts to binary VDF (the outer map has no header)."""

    def dump_map(d):
        out = bytearray()
        for key, value in d.items():
            k = key.encode() + b"\x00"
            if isinstance(value, dict):
                out += bytes([T_MAP]) + k + dump_map(value)
            elif isinstance(value, int):
                out += bytes([T_INT]) + k + struct.pack("<i", value)
            else:
                out += bytes([T_STR]) + k + str(value).encode() + b"\x00"
        out += bytes([T_END])
        return bytes(out)

    return dump_map(obj)


def shortcut_appid(exe, name):
    """The id Steam derives for a shortcut (signed 32-bit as stored in the file)."""
    crc = binascii.crc32((exe + name).encode()) & 0xFFFFFFFF
    value = crc | 0x80000000
    return struct.unpack("<i", struct.pack("<I", value))[0]


def make_entry(exe, icon, start_dir):
    quoted = f'"{exe}"'
    return {
        "appid": shortcut_appid(quoted, APP_NAME),
        "AppName": APP_NAME,
        "Exe": quoted,
        "StartDir": f'"{start_dir}"',
        "icon": icon or "",
        "ShortcutPath": "",
        "LaunchOptions": "",
        "IsHidden": 0,
        "AllowDesktopConfig": 1,
        "AllowOverlay": 1,
        "OpenVR": 0,
        "Devkit": 0,
        "DevkitGameID": "",
        "DevkitOverrideAppID": 0,
        "LastPlayTime": 0,
        "FlatpakAppID": "",
        "tags": {},
    }


def apply(root, action, entry=None):
    """Returns (new_root, changed)."""
    shortcuts = root.get("shortcuts", {})
    kept = [v for v in shortcuts.values() if v.get("AppName") != APP_NAME]
    had = len(kept) != len(shortcuts)
    if action == "add":
        kept.append(entry)
    changed = action == "add" or had
    return {"shortcuts": {str(i): v for i, v in enumerate(kept)}}, changed


def steam_roots(explicit=None):
    if explicit:
        return [explicit]
    home = os.path.expanduser("~")
    candidates = [
        os.path.join(home, ".local/share/Steam"),
        os.path.join(home, ".steam/steam"),
        os.path.join(home, ".var/app/com.valvesoftware.Steam/data/Steam"),
    ]
    seen, out = set(), []
    for c in candidates:
        real = os.path.realpath(c)
        if os.path.isdir(os.path.join(real, "userdata")) and real not in seen:
            seen.add(real)
            out.append(real)
    return out


def steam_running():
    try:
        return subprocess.run(["pgrep", "-x", "steam"], capture_output=True).returncode == 0
    except FileNotFoundError:
        return False


def main(argv=None):
    p = argparse.ArgumentParser()
    p.add_argument("action", choices=["add", "remove", "status"])
    p.add_argument("--exe", required=False, default="")
    p.add_argument("--icon", default="")
    p.add_argument("--steam-root")
    p.add_argument("--force", action="store_true", help="skip the Steam-running check (tests)")
    args = p.parse_args(argv)

    roots = steam_roots(args.steam_root)
    if not roots:
        print("Steam was not found for this user; nothing to do.")
        return 0
    if args.action != "status" and steam_running() and not args.force:
        print("Steam is running. Exit Steam (or switch to Desktop Mode and quit Steam) and try again.",
              file=sys.stderr)
        return 2

    files = []
    for root in roots:
        for user_dir in glob.glob(os.path.join(root, "userdata", "*")):
            if os.path.basename(user_dir) == "0" or not os.path.isdir(user_dir):
                continue
            files.append(os.path.join(user_dir, "config", "shortcuts.vdf"))
    if not files:
        print("No Steam user profiles found; sign in to Steam once first.")
        return 0

    for path in files:
        data = open(path, "rb").read() if os.path.exists(path) else b""
        root = parse(data) if data else {"shortcuts": {}}
        present = any(v.get("AppName") == APP_NAME for v in root.get("shortcuts", {}).values())
        if args.action == "status":
            print(f"{path}: {'present' if present else 'absent'}")
            continue
        entry = None
        if args.action == "add":
            if not args.exe:
                p.error("--exe is required for add")
            entry = make_entry(args.exe, args.icon, os.path.dirname(args.exe))
        new_root, changed = apply(root, args.action, entry)
        if not changed:
            continue
        os.makedirs(os.path.dirname(path), exist_ok=True)
        if data:
            shutil.copy2(path, f"{path}.nexusos-backup-{int(time.time())}")
        tmp = path + ".nexusos-tmp"
        with open(tmp, "wb") as f:
            f.write(dump(new_root))
        os.replace(tmp, path)
        print(f"{'Added to' if args.action == 'add' else 'Removed from'} {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
