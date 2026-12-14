#!/usr/bin/env python3
"""Validate the local release metadata; this does not authorize a tag."""
import argparse
import datetime
import re
import subprocess
import sys
import tomllib
import json
from pathlib import Path

# Single project version grammar for metadata and every development package.
# SemVer core plus optional prerelease; build metadata is intentionally excluded
# from this repository's release/file-name contract. Numeric identifiers may
# not have leading zeroes; all identifiers are ASCII.
CORE_VERSION_PATTERN = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
PRERELEASE_ID = r"(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
VERSION_PATTERN = rf"{CORE_VERSION_PATTERN}(?:-{PRERELEASE_ID}(?:\.{PRERELEASE_ID})*)?"
VERSION = re.compile(VERSION_PATTERN)


def version_core(value):
    if not VERSION.fullmatch(value):
        raise ValueError(f"invalid release version: {value}")
    return value.split("-", 1)[0]

ROOT = Path(__file__).resolve().parent.parent


def validate(packages, locked, changelog, requested=None):
    if not packages:
        raise ValueError("empty workspace")
    versions = set(packages.values())
    if len(versions) != 1:
        raise ValueError(f"workspace version mismatch: {packages}")
    version = versions.pop()
    version_core(version)
    for name, current in packages.items():
        entries = [
            item["version"] for item in locked
            if item["name"] == name and "source" not in item
        ]
        if entries != [current]:
            raise ValueError(f"Cargo.lock mismatch for {name}: {entries}")
    if re.findall(r"^## \[Unreleased\][ \t]*$", changelog, re.M) != ["## [Unreleased]"]:
        raise ValueError("CHANGELOG must have exactly one ## [Unreleased] heading")
    if requested is not None:
        if requested != version:
            raise ValueError(f"requested {requested}, workspace version {version}")
        headings = re.findall(
            rf"^## \[{re.escape(version)}\](.*)$", changelog, re.M
        )
        if len(headings) != 1 or not re.fullmatch(r" - \d{4}-\d{2}-\d{2}", headings[0]):
            raise ValueError(f"missing or duplicate dated CHANGELOG heading for {version}")
        datetime.date.fromisoformat(headings[0][3:])
    return version


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", help="Require an exact dated release entry")
    args = parser.parse_args()
    try:
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
            cwd=ROOT,
            text=True,
        ))
        members = set(metadata["workspace_members"])
        packages = {
            pkg["name"]: pkg["version"] for pkg in metadata["packages"]
            if pkg["id"] in members
        }
        locked = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))["package"]
        changelog = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
        version = validate(packages, locked, changelog, args.version)
    except (ValueError, KeyError, OSError, subprocess.CalledProcessError) as error:
        print(f"Release metadata check failed: {error}", file=sys.stderr)
        return 1
    print(f"Release metadata valid: {version} (not a publication authorization)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
