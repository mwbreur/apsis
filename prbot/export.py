"""Versioned JSON and SARIF 2.1.0 export of review findings (issue #51).

Two machine-readable artifacts are built from the `Finding` objects a review produced:

- ``findings_to_json`` -> a versioned JSON document with run metadata, for data pipelines
  and dashboards. The schema is pinned by ``EXPORT_SCHEMA_VERSION``; bump it only with a
  migration note in CHANGELOG.
- ``sarif_from_findings`` -> a SARIF 2.1.0 log with stable rule IDs, for GitHub Code
  Scanning and other scanning tools. Upload is always opt-in (see the release workflow);
  the engine itself never needs upload permissions.

Security: both exporters only ever see allow-listed Finding fields; prompts, credentials
and raw diffs are unreachable from these functions by construction. As a second layer, any
credential-shaped string inside finding text is redacted, and credential-like values found
in an optional config mapping (``cfg=``) are scrubbed wherever they appear in exported text.
"""

from __future__ import annotations

import hashlib
import json
import re
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path
from typing import Any, Iterable, Mapping, Sequence

from . import __version__
from .models import BLOCKING, Finding

EXPORT_SCHEMA_VERSION = "1.0"
SARIF_VERSION = "2.1.0"
SARIF_SCHEMA_URL = "https://json.schemastore.org/sarif-2.1.0.json"

REDACTED = "[redacted]"

# Credential shapes worth redacting even when no config was supplied.
_SECRET_PATTERNS = (
    re.compile(r"ghp_[A-Za-z0-9]{16,}"),
    re.compile(r"github_pat_[A-Za-z0-9_]{16,}"),
    re.compile(r"sk-[A-Za-z0-9_-]{8,}"),
    re.compile(r"Bearer\s+[A-Za-z0-9._~+/=-]{8,}"),
    re.compile(r"(?i)(api[_-]?key|token|secret|password)\s*[=:]\s*\S+"),
)

# Config keys whose string values are treated as secrets for redaction.
_SECRET_KEY = re.compile(r"(?i)(api[_-]?key|token|secret|password|credential|authorization)")


@dataclass(frozen=True)
class RunMeta:
    """Run metadata attached to every exported artifact."""

    repo: str = ""
    number: int | None = None
    head_sha: str | None = None
    timestamp: str | None = None  # ISO-8601 UTC; defaults to "now" at export time

    def run_block(self) -> dict[str, Any]:
        return {
            "repo": self.repo,
            "pull_request": self.number,
            "head_sha": self.head_sha,
            "timestamp": self.timestamp or _utc_now(),
            "engine_version": __version__,
        }


def rule_id_for(finding: Finding) -> str:
    """Stable, SARIF-safe rule id derived from the finding's stable key.

    The same Finding always yields the same id across runs (Finding.key is itself stable),
    and distinct keys yield distinct ids, so GitHub Code Scanning can correlate alerts over
    time without re-alerting on unchanged findings.
    """
    key = (finding.key or "").strip()
    slug = re.sub(r"[^0-9A-Za-z]+", "-", key).strip("-").lower()[:48]
    digest = hashlib.sha1(key.encode("utf-8")).hexdigest()[:8]
    return f"apsis-{slug}-{digest}" if slug else f"apsis-finding-{digest}"


def _known_secrets(cfg: Mapping[str, Any] | None) -> list[str]:
    """Collect credential-like string values from a config mapping, for redaction."""
    found: list[str] = []

    def walk(node: Any) -> None:
        if isinstance(node, Mapping):
            for key, value in node.items():
                if isinstance(value, str) and _SECRET_KEY.search(str(key)):
                    found.append(value)
                else:
                    walk(value)
        elif isinstance(node, (list, tuple)):
            for item in node:
                walk(item)

    walk(cfg or {})
    return [secret for secret in found if len(secret) >= 8]


def _redact(text: str, secrets: Sequence[str]) -> str:
    """Replace known secret values and credential-shaped strings with a marker."""
    out = text or ""
    for secret in secrets:
        if secret and secret in out:
            out = out.replace(secret, REDACTED)
    for pattern in _SECRET_PATTERNS:
        out = pattern.sub(REDACTED, out)
    return out


def _line_range(finding: Finding) -> tuple[int, int] | None:
    """Normalize start/last line into (start, end) with start <= end, or None if unknown."""
    start, end = finding.start_line, finding.line
    if start is None and end is None:
        return None
    first = start if start is not None else end
    last = end if end is not None else start
    assert first is not None and last is not None
    if first > last:
        first, last = last, first
    return max(first, 1), max(last, 1)


def _dedupe_by_key(findings: Iterable[Finding]) -> list[Finding]:
    """One finding per stable key (first occurrence wins); duplicates are the same problem."""
    seen: set[str] = set()
    unique: list[Finding] = []
    for finding in findings:
        key = finding.key or rule_id_for(finding)
        if key in seen:
            continue
        seen.add(key)
        unique.append(finding)
    return unique


def _finding_record(finding: Finding, secrets: Sequence[str]) -> dict[str, Any]:
    path = (finding.path or "").strip() or None
    lines = _line_range(finding)
    record: dict[str, Any] = {
        "rule_id": rule_id_for(finding),
        "key": finding.key,
        "check": finding.check,
        "title": _redact(finding.title, secrets),
        "severity": "blocking" if finding.severity == BLOCKING else "advisory",
        "detail": _redact(finding.detail, secrets),
        "path": path,
        "start_line": lines[0] if lines else None,
        "end_line": lines[1] if lines else None,
        "recommendation": _redact(finding.recommendation, secrets),
        "references": [_redact(ref, secrets) for ref in finding.references],
    }
    return record


def findings_to_json(findings: Iterable[Finding], pr_meta: RunMeta, *,
                     cfg: Mapping[str, Any] | None = None) -> dict[str, Any]:
    """Versioned JSON document of the review's findings (allow-listed fields only)."""
    secrets = _known_secrets(cfg)
    records = [_finding_record(finding, secrets) for finding in _dedupe_by_key(findings)]
    blocking = sum(1 for record in records if record["severity"] == "blocking")
    run = pr_meta.run_block()
    run.update({"finding_count": len(records), "blocking_count": blocking,
                "advisory_count": len(records) - blocking})
    return {"schema_version": EXPORT_SCHEMA_VERSION, "run": run, "findings": records}


def sarif_from_findings(findings: Iterable[Finding], pr_meta: RunMeta, *,
                        cfg: Mapping[str, Any] | None = None) -> dict[str, Any]:
    """SARIF 2.1.0 log of the review's findings, with stable rule ids and locations.

    Findings without a path are still listed as results (message only, no locations).
    Duplicate Finding keys collapse to one result; every distinct key registers its rule.
    """
    secrets = _known_secrets(cfg)
    rules: dict[str, dict[str, Any]] = {}
    results: list[dict[str, Any]] = []
    for finding in _dedupe_by_key(findings):
        rule_id = rule_id_for(finding)
        level = "error" if finding.severity == BLOCKING else "note"
        title = _redact(finding.title, secrets)
        rules.setdefault(rule_id, {
            "id": rule_id,
            "shortDescription": {"text": title},
            "defaultConfiguration": {"level": level},
        })
        message = title
        if finding.detail:
            message += "\n\n" + _redact(finding.detail, secrets)
        result: dict[str, Any] = {"ruleId": rule_id, "message": {"text": message}}
        path = (finding.path or "").strip() or None
        lines = _line_range(finding)
        if path:
            physical: dict[str, Any] = {"artifactLocation": {"uri": path}}
            if lines:
                physical["region"] = {"startLine": lines[0], "endLine": lines[1]}
            result["locations"] = [{"physicalLocation": physical}]
        results.append(result)

    return {
        "$schema": SARIF_SCHEMA_URL,
        "version": SARIF_VERSION,
        "runs": [{
            "tool": {"driver": {"name": "apsis", "rules": list(rules.values())}},
            "results": results,
        }],
    }


def write_json_file(path: str | Path, data: Any) -> None:
    """Write `data` as indented JSON to `path`, creating parent directories."""
    target = Path(path).expanduser()
    if target.parent != Path("."):
        target.parent.mkdir(parents=True, exist_ok=True)
    with open(target, "w", encoding="utf-8") as stream:
        json.dump(data, stream, indent=2, ensure_ascii=True)
        stream.write("\n")


def _utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")