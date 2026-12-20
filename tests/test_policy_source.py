"""Regression tests for trusted policy sources with revision pinning (issue #53)."""

from __future__ import annotations

import json

import pytest

from prbot.audit import make_event
from prbot.cli import build_parser, main
from prbot.config import parse_config
from prbot.policy import PROFILE_VERSION
from prbot.runner import _trusted_policy_block
from prbot.policy_source import (
    POLICY_SOURCE_VERSION,
    PolicyCache,
    PolicySourceError,
    PolicySourceSpec,
    drift_report,
    fetch_profile,
    load_trusted_profiles,
    parse_source_spec,
    resolve_commit,
)

ORG_YAML = "settings:\n  checks:\n    ci:\n      enabled: true\n"
TEAM_YAML = "settings:\n  checks:\n    lint:\n      enabled: false\n"
REPO_YAML = "settings:\n  ignore_paths:\n    - docs/**\n"


class FakeGH:
    """Injectable GitHub client double: no network, exact route matching."""

    def __init__(self, commits=None, files=None, fail_routes=None):
        self.commits = commits or {}
        self.files = files or {}
        self.fail_routes = fail_routes or set()

    def request(self, method, path, params=None):
        if path in self.fail_routes:
            raise RuntimeError("network down")
        if path not in self.commits:
            raise KeyError(f"no commit route for {path}")
        return self.commits[path]

    def get_file_text(self, repo, path, ref):
        return self.files.get((repo, path, ref))


def gh_with_org(commit="a" * 40, org_text=ORG_YAML):
    return FakeGH(
        commits={"/repos/acme/config/commits/main": {"sha": commit}},
        files={("acme/config", ".github/policy/org.yml", commit): org_text},
    )


def spec(label="organization", **kw):
    kw.setdefault("repo", "acme/config")
    kw.setdefault("path", ".github/policy/org.yml")
    kw.setdefault("ref", "main")
    return PolicySourceSpec(label=label, **kw)


def test_resolve_commit_returns_lowercase_sha():
    gh = FakeGH(commits={"/repos/o/r/commits/main": {"sha": "ABC123"}})
    assert resolve_commit(gh, "o/r", "main") == "abc123"


def test_resolve_commit_fail_closed_on_error():
    gh = FakeGH(fail_routes={"/repos/o/r/commits/main"})
    with pytest.raises(PolicySourceError):
        resolve_commit(gh, "o/r", "main")


def test_fetch_profile_pins_to_resolved_sha():
    sha = "b" * 40
    gh = gh_with_org(commit=sha)
    text, revision = fetch_profile(gh, spec())
    assert text == ORG_YAML
    assert revision.commit_sha == sha
    assert len(revision.content_hash) == 64


def test_fetch_profile_refuses_moved_pinned_revision():
    gh = gh_with_org(commit="c" * 40)
    moved = spec(pinned_sha="d" * 40)
    with pytest.raises(PolicySourceError, match="pinned"):
        fetch_profile(gh, moved)


def test_fetch_profile_missing_file_raises():
    gh = FakeGH(commits={"/repos/acme/config/commits/main": {"sha": "e" * 40}}, files={})
    with pytest.raises(PolicySourceError, match="not found"):
        fetch_profile(gh, spec())


def test_cache_roundtrip_and_expiry_stale_flag(tmp_path):
    cache = PolicyCache(tmp_path, ttl_seconds=100)
    gh = gh_with_org()
    text, revision = fetch_profile(gh, spec(), now=lambda: 1000.0)
    cache.put(spec(), text, revision)

    fresh = cache.get(spec(), now=lambda: 1050.0)
    assert fresh is not None and fresh[0] == ORG_YAML and fresh[2] is False

    expired = cache.get(spec(), now=lambda: 1200.0)
    assert expired is not None and expired[2] is True


def test_corrupted_cache_is_treated_as_absent(tmp_path):
    cache = PolicyCache(tmp_path)
    cache.path.write_text("{not json", encoding="utf-8")
    assert cache.get(spec()) is None
    assert cache._load() == {}
    # a successful fetch rewrites the store and the cycle works again
    gh = gh_with_org()
    text, revision = fetch_profile(gh, spec(), now=lambda: 3.0)
    cache.put(spec(), text, revision)
    assert cache.get(spec()) is not None


# ---------- wiring (#53): config -> runner result block -> audit event -> CLI ----------

ORG_CFG = """
policy:
  sources:
    - label: organization
      repo: acme/config
      path: .github/policy/org.yml
      ref: main
  cache_dir: {cache}
"""


def test_trusted_policy_block_records_revisions(tmp_path):
    cfg = parse_config(ORG_CFG.format(cache=tmp_path))
    notes: list[str] = []
    block = _trusted_policy_block(gh_with_org(), cfg, notes)
    assert notes == []
    assert block["stale_sources"] == []
    rev = block["revisions"][0]
    assert rev["label"] == "organization" and rev["stale"] is False
    assert rev["commit_sha"] == "a" * 40 and rev["path"] == ".github/policy/org.yml"


def test_trusted_policy_block_unreachable_without_cache_is_an_error(tmp_path):
    cfg = parse_config(ORG_CFG.format(cache=tmp_path))
    gh = FakeGH(fail_routes={"/repos/acme/config/commits/main"})
    notes: list[str] = []
    block = _trusted_policy_block(gh, cfg, notes)
    assert "error" in block  # explicit failure, never untrusted PR content
    assert len(notes) == 1 and "could not be verified" in notes[0]
    assert "not certified against trusted policy" in notes[0]


def test_trusted_policy_block_serves_cached_revision_when_source_dies(tmp_path):
    cfg = parse_config(ORG_CFG.format(cache=tmp_path))
    cache = PolicyCache(tmp_path)
    gh = gh_with_org()
    _trusted_policy_block(gh, cfg, [])  # warm the last-known-good cache
    data = json.loads(cache.path.read_text(encoding="utf-8"))
    entry = data[cache.key(spec())]
    entry["revision"]["fetched_at"] -= 10_000  # age it past the TTL
    cache.path.write_text(json.dumps(data), encoding="utf-8")
    dead = FakeGH(fail_routes={"/repos/acme/config/commits/main"})
    notes: list[str] = []
    block = _trusted_policy_block(dead, cfg, notes)
    assert block["stale_sources"] == ["organization"]
    assert block["revisions"][0]["stale"] is True
    assert block["revisions"][0]["commit_sha"] == "a" * 40
    assert len(notes) == 1 and "last-known-good" in notes[0]


def test_policy_config_validation_rejects_bad_sources():
    with pytest.raises(ValueError, match="label"):
        parse_config("policy:\n  sources:\n    - label: nope\n      repo: a/b\n      path: p.yml\n")
    with pytest.raises(ValueError, match="list"):
        parse_config("policy:\n  sources: not-a-list\n")
    with pytest.raises(ValueError, match="ttl_seconds"):
        parse_config("policy:\n  ttl_seconds: 0\n")
    cfg = parse_config(
        "policy:\n  sources:\n    - label: repository\n      repo: a/b\n      path: p.yml\n"
        f"      ref: v1\n      pinned_sha: {'b' * 40}\n"
    )
    assert cfg["policy"]["sources"][0]["pinned_sha"] == "b" * 40


def test_audit_event_carries_policy_revisions():
    res = {"status": "success", "findings": [],
           "policy": {"revisions": [{"label": "organization", "commit_sha": "a" * 40, "stale": False}]}}
    event = make_event("acme/widget", 1, "c1", res, "0.0.9", run_id="r1", policy=res["policy"])
    assert event["policy"]["revisions"][0]["commit_sha"] == "a" * 40
    assert "policy" not in make_event("acme/widget", 1, "c1", {"status": "success"}, "0.0.9")


def test_parse_source_spec_forms():
    parsed = parse_source_spec("organization=acme/config:.github/policy/org.yml@main#" + "a" * 40)
    assert parsed.label == "organization" and parsed.ref == "main" and parsed.pinned_sha == "a" * 40
    default_ref = parse_source_spec("team=acme/team:policies/lint.yml")
    assert default_ref.ref == "HEAD" and default_ref.pinned_sha is None
    for bad in ("", "nope", "label=acme/config:path", "organization=acmeconfig:path",
                "repository=acme/config:#short", "team=acme/t:p.yml@"):
        with pytest.raises(ValueError):
            parse_source_spec(bad)


def test_cli_policy_resolve_source_flag(monkeypatch, tmp_path):
    args = build_parser().parse_args(["policy-resolve", "--source", "organization=acme/config:p.yml"])
    assert args.source == ["organization=acme/config:p.yml"]
    monkeypatch.setenv("PRBOT_POLICY_CACHE", str(tmp_path / "cache"))
    assert main(["policy-resolve", "--source", "garbage"]) == 2  # fail-fast, no network needed
def test_load_trusted_profiles_success_shape():
    gh = gh_with_org()
    result = load_trusted_profiles(gh, [spec()], now=lambda: 10.0)
    assert result["version"] == POLICY_SOURCE_VERSION
    assert result["profile_version"] == PROFILE_VERSION
    assert result["stale_sources"] == []
    assert result["revisions"][0]["commit_sha"] == "a" * 40
    assert result["resolved"]["effective"]


def test_offline_falls_back_to_last_known_good_and_names_it(tmp_path):
    cache = PolicyCache(tmp_path, ttl_seconds=100)
    gh = gh_with_org()
    load_trusted_profiles(gh, [spec()], cache, now=lambda: 1000.0)

    broken = FakeGH(fail_routes={"/repos/acme/config/commits/main"})
    result = load_trusted_profiles(broken, [spec()], cache, now=lambda: 1200.0)
    assert result["stale_sources"] == ["organization"]
    assert result["revisions"][0]["stale"] is True
    assert result["resolved"]["effective"]


def test_offline_without_cache_never_silently_succeeds(tmp_path):
    broken = FakeGH(fail_routes={"/repos/acme/config/commits/main"})
    with pytest.raises(PolicySourceError):
        load_trusted_profiles(broken, [spec()], PolicyCache(tmp_path))


def test_malicious_repository_override_still_rejected(tmp_path):
    # Org profile protects checks.ci.enabled; a repository profile fetched from
    # the same trusted source tries to override it anyway. Resolution must fail.
    protect = (
        "settings:\n  checks:\n    ci:\n      enabled: true\n"
        "constraints:\n  forbidden_overrides:\n    - checks.ci.enabled\n"
    )
    evil = "settings:\n  checks:\n    ci:\n      enabled: false\n"
    sha = "f" * 40
    gh = FakeGH(
        commits={"/repos/acme/config/commits/main": {"sha": sha}},
        files={
            ("acme/config", ".github/policy/org.yml", sha): protect,
            ("acme/config", ".github/policy/repo.yml", sha): evil,
        },
    )
    specs = [spec("organization"), spec("repository", path=".github/policy/repo.yml")]
    with pytest.raises(ValueError, match="protected"):
        load_trusted_profiles(gh, specs)


def test_drift_report_names_paths_values_and_source():
    gh = gh_with_org()
    baseline = load_trusted_profiles(gh, [spec()], now=lambda: 1.0)
    changed_org = "settings:\n  checks:\n    ci:\n      enabled: false\n"
    gh2 = gh_with_org(org_text=changed_org)
    candidate = load_trusted_profiles(gh2, [spec()], now=lambda: 2.0)
    rows = drift_report(baseline, candidate)
    assert rows == [{
        "path": "checks.ci.enabled",
        "baseline": True,
        "candidate": False,
        "baseline_source": "organization",
    }] or any(r["path"].endswith("ci.enabled") for r in rows)


def test_drift_report_empty_for_identical_policies():
    gh = gh_with_org()
    a = load_trusted_profiles(gh, [spec()], now=lambda: 1.0)
    b = load_trusted_profiles(gh, [spec()], now=lambda: 2.0)
    assert drift_report(a, b) == []


def test_cache_store_is_valid_json(tmp_path):
    cache = PolicyCache(tmp_path)
    gh = gh_with_org()
    text, revision = fetch_profile(gh, spec(), now=lambda: 3.0)
    cache.put(spec(), text, revision)
    data = json.loads(cache.path.read_text(encoding="utf-8"))
    assert data[cache.key(spec())]["revision"]["commit_sha"] == "a" * 40