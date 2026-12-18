import json
import os

import pytest

from prbot.audit import append_event, export_events, make_event, read_events


def test_audit_record_is_allowlisted_and_has_stable_trace_fields(tmp_path):
    result = {"ready": True, "blocking": 0, "advisory": 2, "body": "must not persist", "token": "secret"}
    event = make_event("acme/repo", 7, "abc123", result, "0.0.6", run_id="run-1")
    assert event["repository"] == "acme/repo"
    assert event["head_sha"] == "abc123"
    assert event["outcome"] == "ready"
    assert "body" not in event and "token" not in event
    path = tmp_path / "audit" / "runs.jsonl"
    append_event(path, event)
    assert read_events(path) == [event]
    if os.name != "nt":
        assert path.stat().st_mode & 0o077 == 0


def test_audit_export_supports_json_and_csv(tmp_path):
    source = tmp_path / "runs.jsonl"
    append_event(source, make_event("acme/repo", 2, "sha", {"ready": False, "blocking": 1}, "0.0.6"))
    json_path, csv_path = tmp_path / "runs.json", tmp_path / "runs.csv"
    assert export_events(source, json_path, "json") == 1
    assert json.loads(json_path.read_text())[0]["pull_request"] == 2
    assert export_events(source, csv_path, "csv") == 1
    assert "repository,pull_request" in csv_path.read_text()


def test_invalid_jsonl_is_reported(tmp_path):
    path = tmp_path / "broken.jsonl"
    path.write_text("{bad}\n")
    with pytest.raises(ValueError, match="line 1"):
        read_events(path)
