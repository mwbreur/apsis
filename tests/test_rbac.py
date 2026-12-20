"""Regression tests for RBAC + tamper-evident audit (issue #54)."""

from __future__ import annotations

import json
from datetime import datetime, timedelta, timezone

import pytest

from prbot.rbac import (
    GENESIS,
    PERMISSIONS,
    Principal,
    Role,
    append_audit,
    authorize,
    AuthorizationError,
    export_audit,
    make_audit_record,
    read_chain,
    requires_trusted_service,
    verify_chain,
    within_retention,
)


def principal(role: Role, source: str = "trusted-service") -> Principal:
    return Principal(actor=f"{role.value}@corp", role=role, source=source)


@pytest.mark.parametrize("action", ["view", "review_pr", "export_audit", "change_policy"])
def test_matrix_allows_admin_everything(action):
    authorize(principal(Role.POLICY_ADMIN), action)  # must not raise


def test_viewer_cannot_review_or_export():
    with pytest.raises(AuthorizationError):
        authorize(principal(Role.VIEWER), "review_pr")
    with pytest.raises(AuthorizationError):
        authorize(principal(Role.VIEWER), "export_audit")


def test_reviewer_cannot_change_policy_or_approve_exceptions():
    for action in ("change_policy", "approve_exception", "manage_sources"):
        with pytest.raises(AuthorizationError):
            authorize(principal(Role.REVIEWER), action)


def test_unknown_action_fails_closed():
    with pytest.raises(AuthorizationError, match="unknown action"):
        authorize(principal(Role.POLICY_ADMIN), "delete_the_internet")


def test_local_ui_assertion_is_never_trusted():
    with pytest.raises(AuthorizationError, match="untrusted source"):
        authorize(principal(Role.POLICY_ADMIN, source="local-ui"), "change_policy")


def test_every_matrix_action_marks_privileged_consistently():
    privileged = {a for a, roles in PERMISSIONS.items() if Role.VIEWER not in roles}
    assert requires_trusted_service("change_policy")
    assert requires_trusted_service("approve_exception")
    assert not requires_trusted_service("review_pr")
    for action in ("change_policy", "approve_exception", "manage_sources"):
        assert action in privileged


def test_chain_verifies_and_detects_tampering(tmp_path):
    log = tmp_path / "audit.jsonl"
    first = append_audit(log, make_audit_record("change_policy", actor="admin", role="policy_admin", target="org.yml", reason="r1"))
    assert first["prev_hash"] == GENESIS
    append_audit(log, make_audit_record("approve_exception", actor="admin", role="policy_admin", target="pr#5", reason="r2"))
    third = append_audit(log, make_audit_record("manage_sources", actor="admin", role="policy_admin", target="repo.yml", reason="r3"))
    records = verify_chain(log)
    assert len(records) == 3 and records[-1]["hash"] == third["hash"]

    # Tamper with the middle record's content.
    lines = log.read_text(encoding="utf-8").splitlines()
    mutated = json.loads(lines[1])
    mutated["target"] = "pr#999"
    lines[1] = json.dumps(mutated, sort_keys=True)
    log.write_text("\n".join(lines) + "\n", encoding="utf-8")
    with pytest.raises(ValueError, match="hash mismatch"):
        verify_chain(log)


def test_chain_detects_deletion_and_reorder(tmp_path):
    log = tmp_path / "audit.jsonl"
    for i in range(3):
        append_audit(log, make_audit_record("review_pr", actor=f"a{i}", role="reviewer", target=f"pr#{i}"))
    assert len(verify_chain(log)) == 3

    lines = log.read_text(encoding="utf-8").splitlines()
    # Delete the first record: the second now chains from a missing head.
    log.write_text("\n".join(lines[1:]) + "\n", encoding="utf-8")
    with pytest.raises(ValueError, match="prev_hash mismatch"):
        verify_chain(log)

    # Reorder intact records.
    log.write_text("\n".join([lines[2], lines[0], lines[1]]) + "\n", encoding="utf-8")
    with pytest.raises(ValueError, match="prev_hash mismatch"):
        verify_chain(log)


def test_export_is_permission_checked_and_redacted(tmp_path):
    log = tmp_path / "audit.jsonl"
    append_audit(log, make_audit_record("change_policy", actor="admin", role="policy_admin",
                                        target="org.yml", reason="secret-ish reason",
                                        before={"a": 1}, after={"a": 2}))
    dest = tmp_path / "out.jsonl"
    count = export_audit(principal(Role.AUDITOR), log, dest)
    assert count == 1
    row = json.loads(dest.read_text(encoding="utf-8").strip())
    assert set(row) == {"event_id", "timestamp", "actor", "role", "action", "target", "policy_revision"}
    assert "reason" not in row and "before" not in row and "after" not in row

    with pytest.raises(AuthorizationError):
        export_audit(principal(Role.VIEWER), log, tmp_path / "denied.jsonl")


def test_empty_chain_verifies_clean(tmp_path):
    assert verify_chain(tmp_path / "empty.jsonl") == []


def test_retention_window():
    fresh = make_audit_record("view", actor="a", role="viewer", target="t")
    assert within_retention(fresh)
    stale = dict(fresh, timestamp=(datetime.now(timezone.utc) - timedelta(days=400)).isoformat())
    assert not within_retention(stale)
    assert not within_retention({"timestamp": "not-a-date"})


def test_policy_revision_roundtrip_in_record(tmp_path):
    log = tmp_path / "audit.jsonl"
    revision = {"commit_sha": "a" * 40, "content_hash": "b" * 64}
    append_audit(log, make_audit_record("change_policy", actor="admin", role="policy_admin",
                                        target="org.yml", policy_revision=revision))
    record = read_chain(log)[0]
    assert record["policy_revision"] == revision

# ---------------------------------------------------------------------------
# CLI surface (issue #54): audit-export RBAC gate + audit-verify
# ---------------------------------------------------------------------------

def _events_log(tmp_path):
    from prbot.audit import append_event, make_event

    path = tmp_path / "events.jsonl"
    for number in (1, 2):
        append_event(path, make_event("acme/widget", number, f"c{number}", {"status": "success"}, "0.0.9"))
    return path


def test_cli_audit_export_standalone_is_redacted_but_unenforced(monkeypatch, tmp_path):
    from prbot.audit import FIELDS
    from prbot.cli import main

    monkeypatch.delenv("PRBOT_RBAC_ENFORCE", raising=False)
    monkeypatch.delenv("APSIS_ASSERTION_SOURCE", raising=False)
    dest = tmp_path / "out.json"
    assert main(["audit-export", str(_events_log(tmp_path)), str(dest), "--format", "json"]) == 0
    rows = json.loads(dest.read_text())
    assert len(rows) == 2
    assert set(rows[0]) <= set(FIELDS)  # redaction allow-list only


def test_cli_audit_export_local_assertion_fails_closed(monkeypatch, tmp_path):
    from prbot.cli import main

    monkeypatch.delenv("APSIS_ASSERTION_SOURCE", raising=False)
    dest = tmp_path / "out.json"
    rc = main(["audit-export", str(_events_log(tmp_path)), str(dest),
               "--format", "json", "--as", "alice:auditor"])
    assert rc == 2  # a local-cli assertion cannot authorize, enforced or not


def test_cli_audit_export_enforced_requires_trusted_assertion(monkeypatch, tmp_path):
    from prbot.cli import main

    log = _events_log(tmp_path)
    dest = tmp_path / "out.json"
    monkeypatch.setenv("PRBOT_RBAC_ENFORCE", "1")
    assert main(["audit-export", str(log), str(dest), "--format", "json"]) == 2  # no principal
    monkeypatch.delenv("APSIS_ASSERTION_SOURCE", raising=False)
    assert main(["audit-export", str(log), str(dest), "--format", "json", "--as", "alice:auditor"]) == 2
    monkeypatch.setenv("APSIS_ASSERTION_SOURCE", "trusted-service")
    assert main(["audit-export", str(log), str(dest), "--format", "json", "--as", "alice:viewer"]) == 2
    assert main(["audit-export", str(log), str(dest), "--format", "json", "--as", "alice:auditor"]) == 0
    rows = json.loads(dest.read_text())
    assert len(rows) == 2 and rows[0]["event_id"]


def test_cli_audit_verify_detects_tampering(monkeypatch, tmp_path):
    from prbot.cli import main
    from prbot.rbac import append_audit, make_audit_record

    chain = tmp_path / "rbac.jsonl"
    for _ in range(2):
        append_audit(chain, make_audit_record("export_audit", actor="alice", role="auditor", target="log"))
    assert main(["audit-verify", "--rbac-log", str(chain)]) == 0

    lines = chain.read_text().splitlines()
    tampered = json.loads(lines[1])
    tampered["actor"] = "mallory"
    lines[1] = json.dumps(tampered, sort_keys=True)
    chain.write_text("\n".join(lines) + "\n")
    assert main(["audit-verify", "--rbac-log", str(chain)]) == 2

    assert main(["audit-verify"]) == 2  # nothing to verify -> usage error


def test_cli_audit_verify_events_log(monkeypatch, tmp_path):
    from prbot.cli import main

    log = _events_log(tmp_path)
    assert main(["audit-verify", "--events-log", str(log)]) == 0
    with log.open("a") as handle:
        handle.write('{"not": "valid"}\n')
    assert main(["audit-verify", "--events-log", str(log)]) == 2
