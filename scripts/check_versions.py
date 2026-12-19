#!/usr/bin/env python3
"""Fail a release when package metadata disagrees with the requested tag."""
from __future__ import annotations

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def toml_section_version(path: Path, section: str) -> str:
    current_section = None
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("[") and stripped.endswith("]"):
            current_section = stripped[1:-1]
            continue
        if current_section == section:
            match = re.fullmatch(r'version\s*=\s*"([^"]+)"\s*(?:#.*)?', stripped)
            if match:
                return match.group(1)
    raise ValueError(f"version not found in [{section}] in {path}")


def load_versions(root: Path) -> dict[str, str]:
    return {
        "pyproject.toml": toml_section_version(root / "pyproject.toml", "project"),
        "gui/package.json": json.loads(
            (root / "gui/package.json").read_text(encoding="utf-8")
        )["version"],
        "gui/src-tauri/Cargo.toml": toml_section_version(
            root / "gui/src-tauri/Cargo.toml", "package"
        ),
        "gui/src-tauri/tauri.conf.json": json.loads(
            (root / "gui/src-tauri/tauri.conf.json").read_text(encoding="utf-8")
        )["version"],
    }


def check_versions(root: Path, tag: str) -> int:
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        print(f"invalid release tag: {tag!r}; expected vMAJOR.MINOR.PATCH", file=sys.stderr)
        return 2
    expected = tag[1:]
    versions = load_versions(root)
    mismatches = {name: version for name, version in versions.items() if version != expected}
    if mismatches:
        print(f"release tag {tag} expects {expected}, but found:", file=sys.stderr)
        for name, version in mismatches.items():
            print(f"  {name}: {version}", file=sys.stderr)
        return 1
    print(f"All Apsis package versions match {tag}.")
    return 0


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: check_versions.py vX.Y.Z", file=sys.stderr)
        return 2
    return check_versions(ROOT, sys.argv[1])


if __name__ == "__main__":
    raise SystemExit(main())
