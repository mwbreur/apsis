import importlib.util
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def _version_checker():
    script = ROOT / "scripts" / "check_versions.py"
    spec = importlib.util.spec_from_file_location("check_versions", script)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _write_metadata(root: Path, version: str) -> None:
    (root / "pyproject.toml").write_text(
        f'[project]\nname = "apsis"\nversion = "{version}"\n',
        encoding="utf-8",
    )
    (root / "gui" / "package.json").parent.mkdir(parents=True, exist_ok=True)
    (root / "gui" / "package.json").write_text(
        json.dumps({"version": version}), encoding="utf-8"
    )
    (root / "gui" / "src-tauri").mkdir(parents=True, exist_ok=True)
    (root / "gui" / "src-tauri" / "Cargo.toml").write_text(
        f'[package]\nname = "apsis-console"\nversion = "{version}"\n',
        encoding="utf-8",
    )
    (root / "gui" / "src-tauri" / "tauri.conf.json").write_text(
        json.dumps({"version": version}), encoding="utf-8"
    )


def test_version_gate_accepts_current_consistent_metadata():
    pyproject = (ROOT / "pyproject.toml").read_text(encoding="utf-8")
    match = re.search(r'(?ms)^\[project\]\s*.*?^version\s*=\s*"([^"]+)"', pyproject)
    assert match
    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "check_versions.py"), f"v{match.group(1)}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 0, result.stderr


def test_version_gate_rejects_inconsistent_metadata(tmp_path):
    _write_metadata(tmp_path, "0.0.7")
    (tmp_path / "gui/package.json").write_text(
        json.dumps({"version": "0.0.8"}), encoding="utf-8"
    )
    checker = _version_checker()
    assert checker.check_versions(tmp_path, "v0.0.7") == 1


def test_version_gate_rejects_non_semver_tag():
    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "check_versions.py"), "release-latest"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 2
