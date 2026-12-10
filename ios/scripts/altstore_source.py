#!/usr/bin/env python3
# NexusOS — adds a release to the AltStore / SideStore source (ios/altstore/source.json).
# Copyright (C) NexusOS contributors. Licensed under GPL-3.0-only.
"""Usage: altstore_source.py VERSION BUILD IPA_URL IPA_PATH NOTES_FILE

Run by the iOS release workflow after publishing ios-vVERSION. Keeps every version,
newest first, so AltStore can offer updates (and older builds)."""

import datetime
import json
import os
import sys

REPO = "amascaro08/NexusOS"
RAW = f"https://raw.githubusercontent.com/{REPO}/main"
SOURCE = os.path.join(os.path.dirname(__file__), "..", "altstore", "source.json")
BUNDLE = "com.nexusos.ios"


def base() -> dict:
    return {
        "name": "NexusOS",
        "identifier": "io.github.amascaro08.nexusos",
        "subtitle": "Xbox Remote Play and Cloud Gaming",
        "description": "NexusOS for iPhone and iPad: play your Xbox and Xbox Cloud Gaming "
                       "with a controller or touch.",
        "iconURL": f"{RAW}/ios/NexusOS/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png",
        "website": f"https://github.com/{REPO}",
        "tintColor": "2ECC40",
        "apps": [],
        "news": [],
    }


def app_entry() -> dict:
    return {
        "name": "NexusOS",
        "bundleIdentifier": BUNDLE,
        "developerName": "NexusOS contributors",
        "subtitle": "Xbox Remote Play and Cloud Gaming",
        "localizedDescription": (
            "Stream your own Xbox (Remote Play) or Xbox Cloud Gaming. Controllers and "
            "per-game touch layouts, gyro aiming, iPhone Duo fold support, friends and "
            "achievements."
        ),
        "iconURL": f"{RAW}/ios/NexusOS/Resources/Assets.xcassets/AppIcon.appiconset/AppIcon.png",
        "tintColor": "2ECC40",
        "category": "entertainment",
        "screenshots": [],
        "versions": [],
        "appPermissions": {
            "entitlements": [],
            "privacy": {
                "NSLocalNetworkUsageDescription":
                    "NexusOS connects to your Xbox on your home network for Remote Play.",
                "NSPhotoLibraryAddUsageDescription":
                    "NexusOS saves the screenshots you take during a game to your photo library.",
            },
        },
    }


def main() -> None:
    version, build, url, ipa_path, notes_file = sys.argv[1:6]
    try:
        with open(SOURCE, encoding="utf-8") as f:
            source = json.load(f)
    except FileNotFoundError:
        source = base()
    apps = source.setdefault("apps", [])
    app = next((a for a in apps if a.get("bundleIdentifier") == BUNDLE), None)
    if app is None:
        app = app_entry()
        apps.append(app)
    with open(notes_file, encoding="utf-8") as f:
        notes = f.read().strip()
    entry = {
        "version": version,
        "buildVersion": build,
        "date": datetime.date.today().isoformat(),
        "localizedDescription": notes,
        "downloadURL": url,
        "size": os.path.getsize(ipa_path),
        "minOSVersion": "18.0",
    }
    app["versions"] = [entry] + [v for v in app.get("versions", []) if v.get("version") != version]
    os.makedirs(os.path.dirname(SOURCE), exist_ok=True)
    with open(SOURCE, "w", encoding="utf-8") as f:
        json.dump(source, f, indent=2, ensure_ascii=False)
        f.write("\n")


if __name__ == "__main__":
    main()
