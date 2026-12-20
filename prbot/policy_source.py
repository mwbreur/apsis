"""Trusted policy sources with immutable revision pinning and last-known-good caching.

Issue #53: organizations need to distribute trusted policy from an administrator-
controlled source (initially a versioned repository) and prove which exact
revision evaluated a PR. This module fetches profile YAML from trusted repos at
a resolved, immutable commit SHA, caches it with expiry, and degrades to the
last-known-good copy when the source is unavailable — never to untrusted PR
content, and never silently.
"""

from __future__ import annotations

import hashlib
import re
import json
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable

from .policy import PROFILE_VERSION, resolve_profiles


POLICY_SOURCE_VERSION = 1
CACHE_FILE_NAME = "policy-cache.json"


class PolicySourceError(RuntimeError):
    """Trusted policy could not be fetched or verified."""


@dataclass(frozen=True)
class PolicySourceSpec:
    """One administrator-controlled profile source pinned to a repo + path."""

    label: str  # "organization" | "team" | "repository" — matches resolve_profiles roles
    repo: str  # owner/name of the trusted config repository
    path: str  # path of the profile YAML inside that repo
    ref: str = "HEAD"  # branch/tag/commit the admin intends to track
    pinned_sha: str | None = None  # when set, resolution MUST land on exactly this SHA


@dataclass(frozen=True)
class PolicyRevision:
    """Immutable identity of the exact profile bytes that were used."""

    repo: str
    path: str
    requested_ref: str
    commit_sha: str
    content_hash: str  # sha256 of the profile text, hex
    fetched_at: float  # unix epoch seconds (UTC)

    def to_dict(self) -> dict[str, Any]:
        return {
            "repo": self.repo,
            "path": self.path,
            "requested_ref": self.requested_ref,
            "commit_sha": self.commit_sha,
            "content_hash": self.content_hash,
            "fetched_at": self.fetched_at,
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "PolicyRevision":
        return cls(
            repo=str(data["repo"]),
            path=str(data["path"]),
            requested_ref=str(data.get("requested_ref") or ""),
            commit_sha=str(data["commit_sha"]),
            content_hash=str(data["content_hash"]),
            fetched_at=float(data.get("fetched_at") or 0.0),
        )


SOURCE_SPEC = re.compile(
    r"^(organization|team|repository)=([^:/\s]+/[^:\s]+):([^\s@#]+)(?:@([^\s#]+))?(?:#([0-9a-fA-F]{7,40}))?$"
)


def parse_source_spec(text: str) -> PolicySourceSpec:
    """Parse ``label=owner/repo:path[@ref][#pinned_sha]`` into a PolicySourceSpec."""
    match = SOURCE_SPEC.match((text or "").strip())
    if not match:
        raise ValueError(
            "policy source must look like label=owner/repo:path[@ref][#pinned_sha] "
            "(label is organization, team or repository)"
        )
    label, repo, path, ref, pin = match.groups()
    return PolicySourceSpec(label=label, repo=repo, path=path, ref=ref or "HEAD", pinned_sha=pin)


def resolve_commit(gh: Any, repo: str, ref: str) -> str:
    """Resolve a branch/tag/commit ref to its immutable commit SHA (fail closed)."""
    from urllib.parse import quote

    try:
        data = gh.request("GET", f"/repos/{repo}/commits/{quote(ref, safe='')}", params={})
    except Exception as exc:  # network/API errors must never fall through silently
        raise PolicySourceError(f"cannot resolve policy ref {ref!r} in {repo}: {exc}") from exc
    sha = (data or {}).get("sha")
    if not isinstance(sha, str) or not sha.strip():
        raise PolicySourceError(f"policy ref {ref!r} in {repo} did not resolve to a commit SHA")
    return sha.lower()


def fetch_profile(gh: Any, spec: PolicySourceSpec, *, now: Callable[[], float] | None = None) -> tuple[str, PolicyRevision]:
    """Fetch one profile YAML at an immutable revision, honouring pinning."""
    clock = now or time.time
    sha = resolve_commit(gh, spec.repo, spec.ref)
    if spec.pinned_sha and sha != spec.pinned_sha.lower():
        raise PolicySourceError(
            f"policy source {spec.repo}:{spec.path} resolved to {sha[:12]} but is pinned to "
            f"{spec.pinned_sha[:12]} — refusing a moved/unauthorised revision (revoked or forged ref)"
        )
    text = gh.get_file_text(spec.repo, spec.path, sha)
    if text is None:
        raise PolicySourceError(f"policy profile {spec.path} not found at {spec.repo}@{sha[:12]}")
    revision = PolicyRevision(
        repo=spec.repo,
        path=spec.path,
        requested_ref=spec.ref,
        commit_sha=sha,
        content_hash=hashlib.sha256(text.encode("utf-8")).hexdigest(),
        fetched_at=clock(),
    )
    return text, revision


class PolicyCache:
    """Bounded JSON cache with expiry and last-known-good fallback.

    A stale-but-present entry is only reused when the source cannot be reached,
    and every such use is flagged ``stale`` so callers can surface it. There is
    deliberately no path that substitutes untrusted content for a missing policy.
    """

    def __init__(self, directory: str | Path, *, ttl_seconds: float = 3600.0):
        self.directory = Path(directory)
        self.ttl_seconds = max(1.0, float(ttl_seconds))
        self.path = self.directory / CACHE_FILE_NAME

    def _load(self) -> dict[str, Any]:
        if not self.path.exists():
            return {}
        try:
            data = json.loads(self.path.read_text(encoding="utf-8"))
        except (json.JSONDecodeError, OSError):
            # Corrupted store: treat as empty rather than trusting garbage; the
            # next successful fetch rewrites it. Callers see "no cached policy".
            return {}
        return data if isinstance(data, dict) else {}

    def _save(self, data: dict[str, Any]) -> None:
        self.directory.mkdir(parents=True, exist_ok=True)
        tmp = self.path.with_suffix(".tmp")
        tmp.write_text(json.dumps(data, indent=2, sort_keys=True), encoding="utf-8")
        tmp.replace(self.path)

    def key(self, spec: PolicySourceSpec) -> str:
        return f"{spec.repo}/{spec.path}"

    def get(self, spec: PolicySourceSpec, *, now: Callable[[], float] | None = None) -> tuple[str, PolicyRevision, bool] | None:
        """Return (text, revision, stale) for a cached entry, or None when absent/expired-beyond-recovery."""
        clock = now or time.time
        entry = self._load().get(self.key(spec))
        if not isinstance(entry, dict):
            return None
        try:
            revision = PolicyRevision.from_dict(entry["revision"])
            text = str(entry["text"])
        except (KeyError, TypeError, ValueError):
            return None
        stale = (clock() - revision.fetched_at) > self.ttl_seconds
        return text, revision, stale

    def put(self, spec: PolicySourceSpec, text: str, revision: PolicyRevision) -> None:
        data = self._load()
        data[self.key(spec)] = {"text": text, "revision": revision.to_dict()}
        self._save(data)


def load_trusted_profiles(
    gh: Any,
    specs: list[PolicySourceSpec],
    cache: PolicyCache | None = None,
    *,
    now: Callable[[], float] | None = None,
) -> dict[str, Any]:
    """Fetch (or serve last-known-good for) every profile source and resolve them.

    Returns {"version", "resolved": <resolve_profiles result>, "revisions": [...],
    "stale_sources": [...]} — stale sources are always named so the UI/summary can
    show that the effective policy is older than the TTL. A failed fetch never
    falls back to PR-supplied content: only a previously cached trusted copy may
    be reused, and only with the stale flag.
    """
    clock = now or time.time
    profiles_by_label: dict[str, str] = {}
    revisions: list[dict[str, Any]] = []
    stale_sources: list[str] = []
    for spec in specs:
        text: str | None = None
        revision: PolicyRevision | None = None
        try:
            text, revision = fetch_profile(gh, spec, now=clock)
            if cache is not None:
                cache.put(spec, text, revision)
        except PolicySourceError:
            if cache is not None:
                cached = cache.get(spec, now=clock)
                if cached is not None:
                    text, revision, stale = cached
                    revisions.append({**revision.to_dict(), "label": spec.label, "stale": stale})
                    if stale:
                        stale_sources.append(spec.label)
                    continue
            raise
        revisions.append({**revision.to_dict(), "label": spec.label, "stale": False})
        profiles_by_label[spec.label] = text
    resolved = resolve_profiles(
        profiles_by_label.get("organization"),
        profiles_by_label.get("team"),
        profiles_by_label.get("repository"),
    )
    return {
        "version": POLICY_SOURCE_VERSION,
        "profile_version": PROFILE_VERSION,
        "resolved": resolved,
        "revisions": revisions,
        "stale_sources": stale_sources,
    }


def drift_report(baseline: dict[str, Any], candidate: dict[str, Any]) -> list[dict[str, Any]]:
    """Reproducible drift between two resolved policy results.

    Each entry names the dotted path, both values and which source supplied the
    baseline value, so a report can be audited without re-running anything.
    """
    base_eff = baseline.get("resolved", baseline).get("effective", {})
    cand_eff = candidate.get("resolved", candidate).get("effective", {})
    base_sources = baseline.get("resolved", baseline).get("sources", {})

    def flatten(value: dict[str, Any], prefix: str = "") -> dict[str, Any]:
        out: dict[str, Any] = {}
        for key, child in value.items():
            path = f"{prefix}.{key}" if prefix else str(key)
            if isinstance(child, dict) and child:
                out.update(flatten(child, path))
            else:
                out[path] = child
        return out

    base_flat = flatten(base_eff)
    cand_flat = flatten(cand_eff)
    rows: list[dict[str, Any]] = []
    for path in sorted(set(base_flat) | set(cand_flat)):
        before = base_flat.get(path, "<unset>")
        after = cand_flat.get(path, "<unset>")
        if before != after:
            rows.append({
                "path": path,
                "baseline": before,
                "candidate": after,
                "baseline_source": base_sources.get(path, "<none>"),
            })
    return rows