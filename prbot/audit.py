"""Minimal, secret-free, append-only JSONL audit records for local Apsis runs."""
from __future__ import annotations

import csv
import json
import os
from datetime import datetime, timezone
from pathlib import Path
from typing import Any
from uuid import uuid4

FIELDS = (
    "event_id", "run_id", "timestamp", "repository", "pull_request", "head_sha",
    "apsis_version", "outcome", "blocking", "advisory", "paused", "skipped",
    "error", "pushed_fixes",
)


def make_event(repository: str, pull_request: int, head_sha: str | None,
               result: dict[str, Any], version: str, run_id: str | None = None,
               policy: dict[str, Any] | None = None) -> dict[str, Any]:
    """Build an allow-listed record; never persist tokens, diffs, prompts or comment bodies."""
    ready = result.get("ready")
    outcome = "error" if result.get("error") else "skipped" if result.get("skipped") else (
        "ready" if ready else "blocked" if result.get("blocking") else "pending"
    )
    event = {
        "event_id": str(uuid4()),
        "run_id": run_id or str(uuid4()),
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "repository": repository,
        "pull_request": int(pull_request),
        "head_sha": head_sha,
        "apsis_version": version,
        "outcome": outcome,
        "blocking": int(result.get("blocking") or 0),
        "advisory": int(result.get("advisory") or 0),
        "paused": bool(result.get("paused", False)),
        "skipped": result.get("skipped"),
        "error": str(result.get("error"))[:500] if result.get("error") else None,
        "pushed_fixes": bool(result.get("pushed", False)),
    }
    if policy is not None:
        # Trusted policy revision that judged this review (issue #53); revisions carry
        # repo/path/commit SHA/hashes only — never profile content or secrets.
        event["policy"] = policy
    return event


def append_event(path: str | Path, event: dict[str, Any]) -> None:
    target = Path(path).expanduser()
    target.parent.mkdir(parents=True, exist_ok=True)
    # O_APPEND keeps each encoded event as one append operation for concurrent CLI writers.
    line = json.dumps(event, sort_keys=True, ensure_ascii=True) + "\n"
    fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    try:
        os.write(fd, line.encode("utf-8"))
    finally:
        os.close(fd)


def read_events(path: str | Path) -> list[dict[str, Any]]:
    events = []
    with Path(path).expanduser().open(encoding="utf-8") as stream:
        for number, line in enumerate(stream, 1):
            if not line.strip():
                continue
            try:
                event = json.loads(line)
            except json.JSONDecodeError as exc:
                raise ValueError(f"invalid audit JSON on line {number}") from exc
            if not isinstance(event, dict) or not {"event_id", "repository", "pull_request"} <= event.keys():
                raise ValueError(f"invalid audit record on line {number}")
            events.append(event)
    return events


def export_events(source: str | Path, destination: str | Path, fmt: str) -> int:
    events = read_events(source)
    target = Path(destination).expanduser()
    target.parent.mkdir(parents=True, exist_ok=True)
    if fmt == "json":
        target.write_text(json.dumps(events, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    elif fmt == "csv":
        with target.open("w", newline="", encoding="utf-8") as stream:
            writer = csv.DictWriter(stream, fieldnames=FIELDS, extrasaction="ignore")
            writer.writeheader()
            writer.writerows(events)
    else:
        raise ValueError("audit export format must be json or csv")
    return len(events)
