"""Tests for the versioned JSON and SARIF finding export (issue #51). No network access."""

from __future__ import annotations

import argparse
import json
from datetime import datetime

from prbot import __version__
from prbot.export import (EXPORT_SCHEMA_VERSION, REDACTED, RunMeta, findings_to_json,
                          rule_id_for, sarif_from_findings)
from prbot.models import ADVISORY, BLOCKING, Finding

META = RunMeta(repo="acme/widget", number=7, head_sha="a" * 40)


def make_finding(key=None, title="Unused variable", check="lint", severity=ADVISORY,
                 path="src/w.py", line=12, start_line=None, detail="", recommendation="",
                 references=None):
    return Finding(check=check, title=title, severity=severity, detail=detail, path=path,
                   line=line, start_line=start_line, key=key, recommendation=recommendation,
                   references=references or [])


def test_schema_version_present_and_stable():
    data = findings_to_json([make_finding()], META)
    assert data["schema_version"] == EXPORT_SCHEMA_VERSION
    # pinned value: bumping it is a schema migration and must be deliberate
    assert EXPORT_SCHEMA_VERSION == "1.0"


def test_run_metadata():
    meta = RunMeta(repo="acme/widget", number=7, head_sha="a" * 40,
                   timestamp="2026-01-02T03:04:05+00:00")
    data = findings_to_json([make_finding(), make_finding(key="k2", severity=BLOCKING)], meta)
    run = data["run"]
    assert run["repo"] == "acme/widget"
    assert run["pull_request"] == 7
    assert run["head_sha"] == "a" * 40
    assert run["timestamp"] == "2026-01-02T03:04:05+00:00"
    assert run["engine_version"] == __version__
    assert run["finding_count"] == 2 and run["blocking_count"] == 1 and run["advisory_count"] == 1
    # default timestamp is a parseable ISO-8601 UTC string
    default_ts = findings_to_json([], META)["run"]["timestamp"]
    datetime.fromisoformat(default_ts)


def test_rule_ids_stable_across_runs():
    f1 = make_finding(key="lint-noqa")
    f2 = make_finding(key="lint-noqa")  # same finding, reconstructed in a "later run"
    assert rule_id_for(f1) == rule_id_for(f2)
    first = findings_to_json([f1], META)["findings"][0]["rule_id"]
    second = findings_to_json([make_finding(key="lint-noqa")], META)["findings"][0]["rule_id"]
    assert first == second
    # distinct keys get distinct rules; derived keys are stable too
    other = make_finding()  # no explicit key -> derived from check/title/path/line
    assert rule_id_for(other) != rule_id_for(f1)
    assert rule_id_for(other) == rule_id_for(make_finding())


def test_multiline_range_maps_start_before_end():
    finding = make_finding(start_line=5, line=10)
    record = findings_to_json([finding], META)["findings"][0]
    assert record["start_line"] == 5 and record["end_line"] == 10
    region = sarif_from_findings([finding], META)["runs"][0]["results"][0]["locations"][0]\
        ["physicalLocation"]["region"]
    assert region["startLine"] == 5 < region["endLine"] == 10
    # reversed input is normalized so startLine never exceeds endLine
    swapped = make_finding(start_line=10, line=5)
    region2 = sarif_from_findings([swapped], META)["runs"][0]["results"][0]["locations"][0]\
        ["physicalLocation"]["region"]
    assert region2["startLine"] < region2["endLine"]
    # single-line finding: start == end, both >= 1
    single = make_finding(line=7)
    record3 = findings_to_json([single], META)["findings"][0]
    assert record3["start_line"] == 7 and record3["end_line"] == 7
    region3 = sarif_from_findings([single], META)["runs"][0]["results"][0]["locations"][0]\
        ["physicalLocation"]["region"]
    assert region3["startLine"] == 7 and region3["endLine"] == 7


def test_findings_without_path_still_exported():
    finding = make_finding(path=None, line=9)
    data = findings_to_json([finding], META)
    assert len(data["findings"]) == 1 and data["findings"][0]["path"] is None
    results = sarif_from_findings([finding], META)["runs"][0]["results"]
    assert len(results) == 1  # still listed, just without locations
    assert "locations" not in results[0]
    assert results[0]["ruleId"] and results[0]["message"]["text"]


def test_missing_or_empty_path_normalized():
    # deleted files / empty paths must never produce an empty artifactLocation.uri
    for bad_path in (None, "", "   "):
        data = findings_to_json([make_finding(path=bad_path)], META)
        assert data["findings"][0]["path"] is None
        results = sarif_from_findings([make_finding(path=bad_path)], META)["runs"][0]["results"]
        assert "locations" not in results[0]


def test_duplicate_keys_deduped_but_rules_registered():
    dupes = [make_finding(key="ci-failing"), make_finding(key="ci-failing", title="same key again")]
    unique = make_finding(key="overlap-duplicate")
    data = findings_to_json(dupes + [unique], META)
    assert len(data["findings"]) == 2  # duplicate key collapsed, distinct key kept

    sarif = sarif_from_findings(dupes + [unique], META)["runs"][0]
    rule_ids = [rule["id"] for rule in sarif["tool"]["driver"]["rules"]]
    assert len(rule_ids) == len(set(rule_ids)) == 2
    result_ids = [result["ruleId"] for result in sarif["results"]]
    assert len(result_ids) == 2 and set(result_ids) <= set(rule_ids)


def test_no_secrets_in_serialized_output():
    token = "ghp_" + "aB3dE4f5" * 4 + "g6H7"  # GitHub-PAT-shaped, matches a redaction pattern
    api_key = "sk-live-9f8e7d6c5b4a3210"
    cfg = {"llm": {"api_key": api_key}, "github": {"token": token},
           "prompts": {"system_prompt": "internal prompt text that must never be exported"}}
    leaked = make_finding(detail=f"Authorization failed with {token}; key ***",
                          recommendation=f"rotate the key ({api_key})")
    for export in (findings_to_json, sarif_from_findings):
        data = export([leaked], META, cfg=cfg)
        text = json.dumps(data)
        assert token not in text and api_key not in text
        assert "internal prompt text" not in text
        assert REDACTED in text
    # even without cfg, credential-shaped strings inside findings are redacted
    data = findings_to_json([leaked], META)
    assert token not in json.dumps(data) and api_key not in json.dumps(data)


def test_sarif_structure():
    findings = [make_finding(key="lint-x", severity=BLOCKING, start_line=3, line=6),
                make_finding(key="docs-y", path=None)]
    sarif = sarif_from_findings(findings, META)
    assert sarif["version"] == "2.1.0"
    assert sarif["$schema"] == "https://json.schemastore.org/sarif-2.1.0.json"
    runs = sarif["runs"]
    assert len(runs) == 1
    driver = runs[0]["tool"]["driver"]
    assert driver["name"] == "apsis"
    rules = driver["rules"]
    assert rules and all(rule["id"] for rule in rules)
    levels = {rule["id"]: rule["defaultConfiguration"]["level"] for rule in rules}
    results = runs[0]["results"]
    assert {result["ruleId"] for result in results} <= set(levels)
    blocking_id = rule_id_for(findings[0])
    assert levels[blocking_id] == "error"
    assert levels[rule_id_for(findings[1])] == "note"
    located = next(result for result in results if "locations" in result)
    physical = located["locations"][0]["physicalLocation"]
    assert physical["artifactLocation"]["uri"] == "src/w.py"
    assert physical["region"]["startLine"] == 3 and physical["region"]["endLine"] == 6
    assert "Unused variable" in located["message"]["text"]


def test_json_record_shape_is_allow_listed():
    record = findings_to_json([make_finding(references=["https://example.com/x"])], META)["findings"][0]
    assert set(record) == {"rule_id", "key", "check", "title", "severity", "detail", "path",
                           "start_line", "end_line", "recommendation", "references"}
    assert record["severity"] in ("blocking", "advisory")


def test_review_command_writes_exports(tmp_path, capsys):
    from prbot import cli
    from .fakes import FakeGitHub, pr_data

    gh = FakeGitHub()
    gh.prs[1] = pr_data(number=1, repo="acme/widget", head_sha="a" * 40)
    json_path = tmp_path / "nested" / "findings.json"
    sarif_path = tmp_path / "findings.sarif"
    args = argparse.Namespace(repo="acme/widget", number=1, force=False, fresh_model=False,
                              fix=False, no_lint=True, audit_log=None, workspace=None,
                              dry_run=False, verbose=False, json_out=str(json_path),
                              sarif_out=str(sarif_path))
    rc = cli.cmd_review(args, gh)
    assert rc in (0, 1)
    out = capsys.readouterr().out
    assert str(json_path) in out and str(sarif_path) in out
    data = json.loads(json_path.read_text(encoding="utf-8"))
    assert data["schema_version"] == EXPORT_SCHEMA_VERSION
    assert data["run"]["repo"] == "acme/widget" and data["run"]["pull_request"] == 1
    assert data["run"]["head_sha"] == "a" * 40
    sarif = json.loads(sarif_path.read_text(encoding="utf-8"))
    assert sarif["version"] == "2.1.0"
    driver = sarif["runs"][0]["tool"]["driver"]
    assert {result["ruleId"] for result in sarif["runs"][0]["results"]} <= \
        {rule["id"] for rule in driver["rules"]}


def test_review_parser_accepts_export_options():
    from prbot.cli import build_parser

    args = build_parser().parse_args(
        ["review", "acme/widget", "3", "--json-out", "f.json", "--sarif-out", "f.sarif"])
    assert args.cmd == "review" and args.json_out == "f.json" and args.sarif_out == "f.sarif"


def test_export_options_optional():
    from prbot.cli import build_parser

    args = build_parser().parse_args(["review", "acme/widget", "3"])
    assert args.json_out is None and args.sarif_out is None