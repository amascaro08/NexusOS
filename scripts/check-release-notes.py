#!/usr/bin/env python3
"""Require device test and recovery instructions before building a release."""
import re
import sys
from pathlib import Path


def release_notes(changelog, version):
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("Expected a stable X.Y.Z release version")
    heading = re.search(r"^## \[?" + re.escape(version) + r"(?=[\]\s—-]|$).*\n", changelog, re.M)
    if not heading:
        raise ValueError(f"Missing CHANGELOG.md entry for {version}")
    body = changelog[heading.end():]
    next_release = re.search(r"^## ", body, re.M)
    return body[:next_release.start()] if next_release else body


def validate(changelog, version):
    notes = release_notes(changelog, version)
    for heading in ("Test on the ROG Ally", "Risks and rollback"):
        section = re.search(r"^### " + re.escape(heading) + r"\s*\n(.*?)(?=^### |\Z)", notes, re.M | re.S)
        if not section or len(section.group(1).strip()) < 40:
            raise ValueError(f"{version}: add substantive '### {heading}' instructions")
    return notes


if __name__ == "__main__":
    try:
        if len(sys.argv) != 2:
            raise ValueError("Usage: check-release-notes.py X.Y.Z")
        validate(Path("CHANGELOG.md").read_text(encoding="utf-8"), sys.argv[1])
    except ValueError as error:
        sys.exit(str(error))
