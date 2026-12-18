import subprocess
import sys
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def test_version_gate_accepts_current_consistent_metadata():
    with (ROOT / "pyproject.toml").open("rb") as stream:
        version = tomllib.load(stream)["project"]["version"]
    result = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "check_versions.py"), f"v{version}"],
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
