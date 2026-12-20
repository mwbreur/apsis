"""Regression tests for issue #45: zip caps/malformed archives, patch containment in
Workspace.apply(), reset symlink containment, and malformed GITHUB_EVENT_PATH payloads."""
import io
import json
import os
import subprocess
import zipfile

from prbot.cli import cmd_event
from prbot.github import GitHub
from prbot.workspace import Workspace

from .fakes import FakeGitHub


def _args():
    return type("A", (), {"workspace": None, "verbose": False, "dry_run": True})()


# ------------------------------------------------------------------ zip download caps

def test_zip_internal_uncompressed_total_over_cap_is_rejected(monkeypatch):
    # Few entries, but compressible content whose real total exceeds the cap. The outer
    # artifact header stays under the cap so the declared-size precheck does not fire.
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("big1.bin", b"\0" * 5_000)
        zf.writestr("big2.bin", b"\0" * 5_000)
    blob = buf.getvalue()
    gh = GitHub(token=None)
    monkeypatch.setattr(gh, "request", lambda *a, **k: blob)
    art = {"id": 1, "size_in_bytes": len(blob), "archive_download_url": "https://api.github.com/x"}
    assert gh.download_artifact(art, max_bytes=1_000) is None


def test_malformed_archive_is_rejected_not_raised(monkeypatch):
    gh = GitHub(token=None)
    blob = b"PK\x03\x04this is not a real zip payload at all"
    monkeypatch.setattr(gh, "request", lambda *a, **k: blob)
    art = {"id": 2, "size_in_bytes": len(blob), "archive_download_url": "https://api.github.com/x"}
    # Before the fix this raised zipfile.BadZipFile out of download_artifact.
    assert gh.download_artifact(art, max_bytes=1_000_000) is None


# ------------------------------------------------------------------ Workspace.apply containment

def _repo(tmp_path, files):
    repo = tmp_path / "r"
    repo.mkdir()
    for name, data in files.items():
        (repo / name).parent.mkdir(parents=True, exist_ok=True)
        (repo / name).write_bytes(data)
    for cmd in (["git", "init", "-q"], ["git", "add", "."],
                ["git", "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"]):
        subprocess.run(cmd, cwd=repo, check=True)
    return str(repo)


def test_apply_refuses_patch_touching_paths_outside_allowed(tmp_path):
    ws_path = _repo(tmp_path, {"a.txt": b"a\n", "b.txt": b"b\n"})
    ws = Workspace(ws_path)
    with open(os.path.join(ws_path, "b.txt"), "wb") as fh:
        fh.write(b"B\n")
    diff = ws.diff()
    ws.reset()  # restore tracked files so the disk state is the committed one

    assert not ws.apply(diff, allowed={"a.txt"})
    with open(os.path.join(ws_path, "b.txt"), "rb") as fh:
        assert fh.read() == b"b\n", "rejected patch must not have been written to disk"

    # Control: with b.txt in the allowed set the same patch applies.
    assert ws.apply(diff, allowed={"a.txt", "b.txt"})
    with open(os.path.join(ws_path, "b.txt"), "rb") as fh:
        # Windows CI applies CRLF conversion via git autocrlf; compare
            # newline-normalised bytes so the test is platform-proof.
            assert fh.read().replace(b"\r\n", b"\n") == b"B\n"


def test_apply_refuses_new_file_outside_allowed(tmp_path):
    ws_path = _repo(tmp_path, {"a.txt": b"a\n"})
    ws = Workspace(ws_path)
    patch = ("diff --git a/new.txt b/new.txt\n"
             "new file mode 100644\n"
             "--- /dev/null\n"
             "+++ b/new.txt\n"
             "@@ -0,0 +1 @@\n"
             "+hello\n")
    assert not ws.apply(patch, allowed={"a.txt"})
    assert not os.path.exists(os.path.join(ws_path, "new.txt"))


# ------------------------------------------------------------------ reset symlink containment

def test_reset_unlinks_symlinks_without_touching_external_targets(tmp_path):
    repo = tmp_path / "repo"
    repo.mkdir()
    outside = tmp_path / "outside"
    outside.mkdir()
    sentinel_file = outside / "sentinel.txt"
    sentinel_file.write_text("keep me")
    outside_dir = outside / "dir"
    outside_dir.mkdir()
    (outside_dir / "inner.txt").write_text("keep me too")
    (repo / "base.txt").write_text("base")
    for cmd in (["git", "init", "-q"], ["git", "add", "."],
                ["git", "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init"]):
        subprocess.run(cmd, cwd=repo, check=True)

    os.symlink(str(sentinel_file), str(repo / "link.txt"))
    os.symlink(str(outside_dir), str(repo / "dirlink"))

    ws = Workspace(str(repo))
    ws.reset(keep_untracked=set())

    assert not os.path.lexists(os.path.join(str(repo), "link.txt"))
    assert not os.path.lexists(os.path.join(str(repo), "dirlink"))
    assert sentinel_file.read_text() == "keep me"
    assert (outside_dir / "inner.txt").read_text() == "keep me too"


# ------------------------------------------------------------------ malformed event payloads

def test_event_path_with_garbage_json_returns_2(monkeypatch, tmp_path):
    bad = tmp_path / "event.json"
    bad.write_text("{not json at all")
    monkeypatch.setenv("GITHUB_EVENT_NAME", "pull_request")
    monkeypatch.setenv("GITHUB_EVENT_PATH", str(bad))
    monkeypatch.setenv("GITHUB_REPOSITORY", "acme/widget")
    assert cmd_event(_args(), FakeGitHub()) == 2


def test_event_path_pointing_at_a_directory_returns_2(monkeypatch, tmp_path):
    # Portable "unreadable": opening a directory raises IsADirectoryError (an OSError),
    # unlike chmod-based tricks which fail when tests run as root.
    monkeypatch.setenv("GITHUB_EVENT_NAME", "pull_request")
    monkeypatch.setenv("GITHUB_EVENT_PATH", str(tmp_path))
    monkeypatch.setenv("GITHUB_REPOSITORY", "acme/widget")
    assert cmd_event(_args(), FakeGitHub()) == 2


def test_pull_request_event_without_number_returns_2(monkeypatch, tmp_path):
    event_file = tmp_path / "event.json"
    event_file.write_text(json.dumps({"action": "opened"}))
    monkeypatch.setenv("GITHUB_EVENT_NAME", "pull_request")
    monkeypatch.setenv("GITHUB_EVENT_PATH", str(event_file))
    monkeypatch.setenv("GITHUB_REPOSITORY", "acme/widget")
    # Before the fix this raised KeyError out of cmd_event.
    assert cmd_event(_args(), FakeGitHub()) == 2


def test_non_object_event_payload_returns_2(monkeypatch, tmp_path):
    event_file = tmp_path / "event.json"
    event_file.write_text(json.dumps([1, 2, 3]))
    monkeypatch.setenv("GITHUB_EVENT_NAME", "pull_request")
    monkeypatch.setenv("GITHUB_EVENT_PATH", str(event_file))
    monkeypatch.setenv("GITHUB_REPOSITORY", "acme/widget")
    assert cmd_event(_args(), FakeGitHub()) == 2