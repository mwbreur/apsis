"""Regression tests for the 2026-12-20 hardening fixes (#38, #39, #44)."""
import io
import json
import zipfile


from prbot import cli
from prbot.github import GitHub

from .fakes import FakeGitHub


class _FakeResp:
    def __init__(self):
        self.headers = {}

    def read(self):
        return b"{}"

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False


class _CapturingOpener:
    def __init__(self):
        self.requests = []

    def open(self, req, timeout=None):
        self.requests.append(req)
        return _FakeResp()


def test_token_only_sent_to_api_host(monkeypatch):
    opener = _CapturingOpener()
    monkeypatch.setattr("prbot.github._OPENER", opener)
    gh = GitHub(token="***")

    # Caller-supplied absolute URL on another host: no credentials may leak.
    gh.request("GET", "https://evil.example/steal", read=True)
    assert opener.requests[-1].get_header("Authorization") is None

    # The configured API host still gets the Bearer token.
    gh.request("GET", "https://api.github.com/user", read=True)
    assert opener.requests[-1].get_header("Authorization") == "Bearer ***"


def _make_zip(names):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        for name in names:
            zf.writestr(name, b"x" * 16)
    return buf.getvalue()


def test_download_artifact_rejects_over_declared_size(monkeypatch):
    gh = GitHub(token=None)
    monkeypatch.setattr(gh, "request", lambda *a, **k: b"not-a-zip")
    art = {"id": 1, "size_in_bytes": 50_000_000, "archive_download_url": "https://api.github.com/x"}
    assert gh.download_artifact(art, max_bytes=20_000_000) is None


def test_download_artifact_caps_at_twenty_files(monkeypatch):
    gh = GitHub(token=None)
    blob = _make_zip([f"f{i:02d}.txt" for i in range(21)])
    monkeypatch.setattr(gh, "request", lambda *a, **k: blob)
    art = {"id": 2, "size_in_bytes": len(blob), "archive_download_url": "https://api.github.com/x"}
    # 21 entries must be rejected (off-by-one fix); 20 are fine.
    assert gh.download_artifact(art, max_bytes=1_000_000) is None
    blob20 = _make_zip([f"f{i:02d}.txt" for i in range(20)])
    monkeypatch.setattr(gh, "request", lambda *a, **k: blob20)
    art["size_in_bytes"] = len(blob20)
    assert len(gh.download_artifact(art, max_bytes=1_000_000)) == 20


def test_download_artifact_rejects_zip_bomb_shaped_payload(monkeypatch):
    # Highly compressible payload: real uncompressed size far over the cap.
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr("bomb.bin", b"\0" * 5_000_000)
    blob = buf.getvalue()
    gh = GitHub(token=None)
    monkeypatch.setattr(gh, "request", lambda *a, **k: blob)
    art = {"id": 3, "size_in_bytes": len(blob), "archive_download_url": "https://api.github.com/x"}
    assert gh.download_artifact(art, max_bytes=1_000_000) is None


def test_cli_pr_input_must_be_integer(monkeypatch, tmp_path):
    event_file = tmp_path / "event.json"
    event_file.write_text(json.dumps({"inputs": {"pr": "abc"}}))
    monkeypatch.setenv("GITHUB_EVENT_NAME", "workflow_dispatch")
    monkeypatch.setenv("GITHUB_EVENT_PATH", str(event_file))
    monkeypatch.setenv("GITHUB_REPOSITORY", "acme/widget")
    args = type("A", (), {"workspace": None, "verbose": False, "dry_run": True})()
    assert cli.cmd_event(args, FakeGitHub()) == 2
