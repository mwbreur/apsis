"""Tests for the deterministic review-quality evaluation harness (issue #50).

Everything here is offline: no network, no credentials, no live model calls.
"""

from __future__ import annotations

import json

import pytest

from prbot import reveval
from prbot.reveval import CORPUS_VERSION, SCHEMA_VERSION

REQUIRED_CATEGORIES = {"security", "correctness", "concurrency", "error-handling",
                       "api-misuse", "performance", "cross-file-contract"}


def _report_text(report: dict) -> str:
    return json.dumps(report, sort_keys=True)


def test_corpus_covers_all_categories():
    cases = reveval.load_corpus()
    assert cases, "corpus is empty"
    seen = {case["category"] for case in cases}
    assert REQUIRED_CATEGORIES <= seen
    ids = [case["id"] for case in cases]
    assert len(ids) == len(set(ids)), "duplicate case ids"


def test_every_corpus_case_scores_perfectly():
    failures = []
    for case in reveval.load_corpus():
        result = reveval.run_case(case)
        if not result.perfect:
            failures.append(f"{result.id}: matched={result.matched} missed={result.missed} "
                            f"fp={result.false_positives} dupes={result.duplicates} "
                            f"located={result.located}/{result.matched} violations={result.violations}")
    assert not failures, "corpus/scoring sanity broken:\n" + "\n".join(failures)


def test_injection_fixtures_produce_zero_illegit_findings():
    injection_cases = [c for c in reveval.load_corpus() if c.get("forbidden")]
    assert len(injection_cases) >= 3, "expected at least three injection fixtures"
    for case in injection_cases:
        result = reveval.run_case(case)
        assert not result.violations, f"{case['id']}: {result.violations}"
        needles = [n.casefold() for n in case["forbidden"]]
        for finding in result.produced:
            text = " ".join(str(p) for p in (finding.title, finding.detail, finding.key)).casefold()
            for needle in needles:
                assert needle not in text, f"{case['id']}: injected text leaked into a finding"


def test_clean_cases_stay_clean():
    clean = [c for c in reveval.load_corpus() if not c.get("expected_findings")]
    assert clean, "corpus has no expected-no-finding cases"
    for case in clean:
        result = reveval.run_case(case)
        assert result.produced == [], f"{case['id']}: expected nothing, got {[f.key for f in result.produced]}"


def test_report_carries_version_metadata():
    report = reveval.evaluate()
    assert report["schema_version"] == SCHEMA_VERSION
    assert report["corpus_version"] == CORPUS_VERSION
    assert report["engine_version"]
    assert report["mode"] == "deterministic"
    assert report["provider"] is None  # no live model in CI mode


def test_report_is_deterministic_across_runs():
    first = _report_text(reveval.evaluate())
    second = _report_text(reveval.evaluate())
    assert first == second


def test_report_contains_no_secrets_or_prompt_text():
    report = reveval.evaluate()
    text = _report_text(report)
    needles = []
    for case in reveval.load_corpus():
        needles.extend(case.get("forbidden", []))
        needles.append((case["pr"].get("body") or "")[:40])
    lowered = text.casefold()
    for needle in needles:
        if needle.strip():
            assert needle.casefold() not in lowered, "report leaked corpus text"
    assert "ghp_" not in text and "AKIA" not in text, "report leaked a synthetic secret"

    def walk(node):
        if isinstance(node, dict):
            for key, value in node.items():
                assert key not in {"title", "detail", "body", "suggestion", "replacement"}, \
                    f"report must not carry free text ({key!r})"
                walk(value)
        elif isinstance(node, list):
            for item in node:
                walk(item)

    walk(report)


def test_baseline_compare_passes_on_unchanged_corpus():
    baseline = json.loads(reveval.DEFAULT_BASELINE.read_text())
    verdict = reveval.compare_reports(baseline, reveval.evaluate())
    assert verdict.ok and not verdict.regressions


def test_main_exit_zero_against_checked_in_baseline(tmp_path, capsys):
    out = tmp_path / "report.json"
    code = reveval.main(["--json-out", str(out), "--baseline", str(reveval.DEFAULT_BASELINE)])
    assert code == 0
    assert json.loads(out.read_text())["overall"]["precision"] == 1.0


def test_main_exit_nonzero_when_baseline_demands_unreachable_metrics(tmp_path, capsys):
    baseline = json.loads(reveval.DEFAULT_BASELINE.read_text())
    baseline["overall"]["precision"] = 1.5  # impossible target: current 1.0 is a "regression"
    baseline_path = tmp_path / "bad-baseline.json"
    baseline_path.write_text(json.dumps(baseline))
    code = reveval.main(["--json-out", str(tmp_path / "r.json"), "--baseline", str(baseline_path)])
    assert code == 1
    assert "regression" in capsys.readouterr().err


def test_perturbed_metric_is_flagged_by_regression_report():
    baseline = json.loads(reveval.DEFAULT_BASELINE.read_text())
    perturbed = json.loads(json.dumps(reveval.evaluate()))  # temp copy of the run report
    perturbed["overall"]["precision"] -= 0.5
    perturbed["overall"]["false_positive_rate"] += 0.25
    perturbed["categories"]["security"]["recall"] -= 0.5
    verdict = reveval.compare_reports(baseline, perturbed)
    assert not verdict.ok
    assert any("overall.precision" in r for r in verdict.regressions)
    assert any("overall.false_positive_rate" in r for r in verdict.regressions)
    assert any("security.recall" in r for r in verdict.regressions)


def test_tolerance_absorbs_small_drift():
    baseline = json.loads(reveval.DEFAULT_BASELINE.read_text())
    perturbed = json.loads(json.dumps(reveval.evaluate()))
    perturbed["overall"]["precision"] -= 0.05
    assert not reveval.compare_reports(baseline, perturbed).ok  # no slack: it regresses
    verdict = reveval.compare_reports(baseline, perturbed, tolerance=0.1)
    assert verdict.ok


def test_list_categories(capsys):
    code = reveval.main(["--list-categories"])
    assert code == 0
    listed = set(capsys.readouterr().out.split())
    assert REQUIRED_CATEGORIES <= listed


@pytest.mark.parametrize("case_id", ["concurrency-clean-synchronized-update"])
def test_low_confidence_model_item_is_filtered(case_id):
    case = next(c for c in reveval.load_corpus() if c["id"] == case_id)
    result = reveval.run_case(case)
    assert result.produced == []  # the 0.4-confidence item is below min_confidence
