import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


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


def test_version_gate_rejects_non_semver_tag():
    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "check_versions.py"), "release-latest"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert result.returncode == 2
