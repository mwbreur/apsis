"""Trusted role-based administration and tamper-evident audit records (issue #54).

Design rules baked into this module:

* The desktop Console stays read-only for GitHub operations. Roles here describe
  what a *trusted* control plane may do; a local UI flag never grants anything.
* Privileged actions (policy changes, exception approvals) are marked
  ``trusted_service_only`` — they must be authorized server-side by an
  administrator-controlled service or GitHub App workflow, never by local state.
* Audit records are hash-chained: each record embeds the sha256 of its
  predecessor, so deletion, reordering or mutation of any past record breaks
  verification of every following record.
* Audit export is permission-checked and redacted to an allow-list; secrets,
  prompts and PR bodies never leave the process.
"""

from __future__ import annotations

import hashlib
import json
from dataclasses import dataclass
from datetime import datetime, timezone
from enum import Enum
from pathlib import Path
from typing import Any


GENESIS = "0" * 64


class Role(str, Enum):
    VIEWER = "viewer"
    REVIEWER = "reviewer"
    POLICY_ADMIN = "policy_admin"
    AUDITOR = "auditor"


# Explicit permission matrix: action -> roles allowed. Fail closed on anything absent.
PERMISSIONS: dict[str, frozenset[Role]] = {
    # Read-only operations (safe for the desktop client against GitHub).
    "view": frozenset({Role.VIEWER, Role.REVIEWER, Role.POLICY_ADMIN, Role.AUDITOR}),
    "review_pr": frozenset({Role.REVIEWER, Role.POLICY_ADMIN}),
    "export_audit": frozenset({Role.AUDITOR, Role.POLICY_ADMIN}),
    "view_policy": frozenset({Role.VIEWER, Role.REVIEWER, Role.POLICY_ADMIN, Role.AUDITOR}),
    # Privileged operations: trusted service only — listed so the matrix is complete
    # and local code can prove it must NOT authorize them from UI state.
    "change_policy": frozenset({Role.POLICY_ADMIN}),
    "approve_exception": frozenset({Role.POLICY_ADMIN}),
    "manage_sources": frozenset({Role.POLICY_ADMIN}),
}

TRUSTED_SERVICE_ONLY = frozenset({"change_policy", "approve_exception", "manage_sources"})


class AuthorizationError(RuntimeError):
    """Action denied — unknown role, unknown action, or privileged action from untrusted context."""


@dataclass(frozen=True)
class Principal:
    """An identity asserted by a trusted service, never by local UI state."""

    actor: str  # e.g. user login or service id
    role: Role
    source: str = "trusted-service"  # provenance of this assertion; anything else is refused


def authorize(principal: Principal, action: str) -> None:
    """Raise unless the principal's role may perform ``action`` from a trusted source."""
    if principal.source != "trusted-service":
        raise AuthorizationError(
            f"principal {principal.actor!r} asserted by untrusted source {principal.source!r}; "
            "local UI state cannot authorize actions"
        )
    allowed = PERMISSIONS.get(action)
    if allowed is None:
        raise AuthorizationError(f"unknown action {action!r} — failing closed")
    if principal.role not in allowed:
        raise AuthorizationError(f"role {principal.role.value!r} may not perform {action!r}")


def requires_trusted_service(action: str) -> bool:
    return action in TRUSTED_SERVICE_ONLY


# ---------------------------------------------------------------------------
# Tamper-evident audit chain
# ---------------------------------------------------------------------------

AUDIT_FIELDS = (
    "event_id", "timestamp", "actor", "role", "action", "target", "reason",
    "policy_revision", "before", "after",
)

EXPORT_ALLOW_LIST = ("event_id", "timestamp", "actor", "role", "action", "target", "policy_revision")


def _canonical(record: dict[str, Any]) -> str:
    return json.dumps(record, sort_keys=True, ensure_ascii=True, separators=(",", ":"))


def record_hash(record: dict[str, Any]) -> str:
    """sha256 over the canonical JSON of the record including its prev_hash field."""
    return hashlib.sha256(_canonical(record).encode("utf-8")).hexdigest()


def make_audit_record(action: str, *, actor: str, role: str, target: str,
                      reason: str = "", policy_revision: dict[str, Any] | None = None,
                      before: Any = None, after: Any = None, prev_hash: str = GENESIS) -> dict[str, Any]:
    record = {
        "event_id": hashlib.sha256(_canonical({"a": action, "t": target, "p": prev_hash}).encode()).hexdigest()[:32],
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "actor": actor,
        "role": role,
        "action": action,
        "target": target,
        "reason": reason[:1000],
        "policy_revision": policy_revision,
        "before": before,
        "after": after,
        "prev_hash": prev_hash,
    }
    record["hash"] = record_hash(record)
    return record


def append_audit(path: str | Path, record: dict[str, Any]) -> dict[str, Any]:
    """Append one chained record, chaining from the current chain head."""
    target = Path(path).expanduser()
    target.parent.mkdir(parents=True, exist_ok=True)
    events = read_chain(target)
    prev_hash = events[-1]["hash"] if events else GENESIS
    chained = dict(record)
    chained.pop("hash", None)  # never hash a stale hash field; verify excludes it
    chained["prev_hash"] = prev_hash
    chained["hash"] = record_hash(chained)
    import os

    fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    try:
        os.write(fd, (_canonical(chained) + "\n").encode("utf-8"))
    finally:
        os.close(fd)
    return chained


def read_chain(path: str | Path) -> list[dict[str, Any]]:
    records = []
    target = Path(path).expanduser()
    if not target.exists():
        return []
    with target.open(encoding="utf-8") as stream:
        for line in stream:
            if line.strip():
                records.append(json.loads(line))
    return records


def verify_chain(path: str | Path) -> list[dict[str, Any]]:
    """Return the chain and raise on any break: mutation, deletion, reorder or forge."""
    records = read_chain(path)
    prev = GENESIS
    for number, record in enumerate(records, 1):
        if record.get("prev_hash") != prev:
            raise ValueError(f"audit chain broken at record {number}: prev_hash mismatch (deletion or reorder)")
        stored = record.get("hash")
        bare = {key: value for key, value in record.items() if key != "hash"}
        if stored != record_hash(bare):
            raise ValueError(f"audit chain broken at record {number}: content hash mismatch (tampering)")
        prev = stored
    return records


def export_audit(principal: Principal, path: str | Path, destination: str | Path) -> int:
    """Permission-checked, redacted CSV/JSONL export of the audit chain."""
    authorize(principal, "export_audit")
    records = verify_chain(path)
    dest = Path(destination).expanduser()
    dest.parent.mkdir(parents=True, exist_ok=True)
    count = 0
    with dest.open("w", encoding="utf-8") as stream:
        for record in records:
            row = {key: record.get(key) for key in EXPORT_ALLOW_LIST}
            stream.write(json.dumps(row, sort_keys=True, ensure_ascii=True) + "\n")
            count += 1
    return count


RETENTION_DAYS = 365


def within_retention(record: dict[str, Any], *, now: datetime | None = None) -> bool:
    """True while the record is inside the retention window (deletion after that)."""
    clock = now or datetime.now(timezone.utc)
    try:
        stamp = datetime.fromisoformat(str(record.get("timestamp")))
    except ValueError:
        return False
    if stamp.tzinfo is None:
        stamp = stamp.replace(tzinfo=timezone.utc)
    return (clock - stamp).days <= RETENTION_DAYS