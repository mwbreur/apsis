#!/usr/bin/env python3
"""Fail a release when package metadata disagrees with the requested tag."""
from __future__ import annotations

import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: check_versions.py vX.Y.Z", file=sys.stderr)
        return 2
    tag = sys.argv[1]
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        print(f"invalid release tag: {tag!r}; expected vMAJOR.MINOR.PATCH", file=sys.stderr)
        return 2
    expected = tag[1:]
    with (ROOT / "pyproject.toml").open("rb") as stream:
        python_version = tomllib.load(stream)["project"]["version"]
    frontend_version = json.loads((ROOT / "gui/package.json").read_text())["version"]
    with (ROOT / "gui/src-tauri/Cargo.toml").open("rb") as stream:
        rust_version = tomllib.load(stream)["package"]["version"]
    tauri_version = json.loads((ROOT / "gui/src-tauri/tauri.conf.json").read_text())["version"]

    versions = {
        "pyproject.toml": python_version,
        "gui/package.json": frontend_version,
        "gui/src-tauri/Cargo.toml": rust_version,
        "gui/src-tauri/tauri.conf.json": tauri_version,
    }
    mismatches = {name: version for name, version in versions.items() if version != expected}
    if mismatches:
        print(f"release tag {tag} expects {expected}, but found:", file=sys.stderr)
        for name, version in mismatches.items():
            print(f"  {name}: {version}", file=sys.stderr)
        return 1
    print(f"All Apsis package versions match {tag}.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
