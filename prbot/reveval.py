"""Deterministic review-quality evaluation harness (issue #50).

Runs the credential-free part of the Apsis review pipeline against a checked-in
corpus of synthetic fixtures (``evals/corpus/``) and scores it:

* the deterministic checks in ``prbot/checks/`` (via :func:`prbot.checks.run_checks`),
* canned "provider" payloads passed through :func:`prbot.llm.validate_review`, which
  is exactly the validator a live model response would go through.

Nothing here touches the network or needs credentials, so CI can run it as a gate.

Metrics (per category and overall)
----------------------------------
A produced finding *matches* an expected finding when the check name is equal, the
path is equal (when the expectation names one), and the severity is equal (when the
expectation names one). Matching is greedy in corpus order; each finding matches at
most one expectation.

* ``precision``  = matched / produced findings
* ``recall``     = matched / expected findings (1.0 when nothing is expected)
* ``false_positive_rate`` = unmatched produced findings / produced findings
* ``location_accuracy``   = matched pairs whose line falls inside the expected range
  (a finding's own ``start_line..line`` range counts; an expectation without a line,
  or a finding without one -- e.g. CI/size/description checks -- is location-neutral)
* ``duplicate_rate``      = (produced - distinct keys) / produced findings

The report dict carries ``schema_version``, ``engine_version`` and ``corpus_version``
so results stay comparable across prompt/schema/cache revisions, and contains only
identifiers and counts -- never titles, details or PR text -- so reports are safe to
publish as CI artifacts.

Live-provider comparison (design note, NOT implemented here)
-------------------------------------------------------------
A future runner would reuse :func:`load_corpus`/:func:`run_case`, but replace the
canned ``llm_response`` with a real :class:`prbot.llm.Provider` call under
deterministic settings (temperature 0, fixed model id recorded from
``prbot.llm.model_for``), stamp ``report["provider"]`` with the provider name and
model id, and keep the same scoring/metrics so before/after evidence is directly
comparable against this baseline. Live runs must stay opt-in: flaky model output
must not become a required CI gate.
"""

from __future__ import annotations

import argparse
import json
import sys
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from . import __version__
from .checks import Context, run_checks
from .config import parse_config_dict
from .llm import validate_review
from .models import ChangedFile, Finding, PullRequest

SCHEMA_VERSION = "reveval/1"
CORPUS_VERSION = "1"

#: Checks that need live API data or analysis artifacts are excluded so the eval is
#: hermetic; everything else runs with the repo-default configuration.
OFFLINE_CONFIG_OVERRIDE: dict[str, Any] = {
    "execution": "never",
    "checks": {"overlap": {"enabled": False}},
}

CATEGORIES = ("security", "correctness", "concurrency", "error-handling",
              "api-misuse", "performance", "cross-file-contract")

_REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_CORPUS_DIR = _REPO_ROOT / "evals" / "corpus"
DEFAULT_BASELINE = _REPO_ROOT / "evals" / "baseline.json"

#: metrics where a lower value is better; everything else in a scope is higher-is-better.
LOWER_IS_BETTER = {"false_positive_rate", "duplicate_rate"}


class StubGitHub:
    """Offline stand-in for ``prbot.github.GitHub`` covering exactly the calls the
    deterministic checks make: CI snapshots and PR-template lookup."""

    def __init__(self, case: dict[str, Any]):
        ci = case.get("ci") or {}
        self._runs = list(ci.get("check_runs", []))
        self._statuses = list(ci.get("statuses", []))

    def check_runs(self, repo: str, sha: str) -> list[dict[str, Any]]:
        return [dict(r) for r in self._runs]

    def combined_status(self, repo: str, sha: str) -> dict[str, Any]:
        return {"statuses": [dict(s) for s in self._statuses]}

    def get_file_text(self, repo: str, path: str, ref: str) -> str:
        return ""  # fixtures ship no PR template


@dataclass
class CaseResult:
    """Scored outcome of one corpus case."""

    id: str
    category: str
    produced: list[Finding] = field(default_factory=list)
    matched: int = 0
    located: int = 0
    false_positives: list[str] = field(default_factory=list)  # finding keys
    missed: list[str] = field(default_factory=list)  # expectation descriptions
    duplicates: int = 0
    violations: list[str] = field(default_factory=list)  # illegit findings from injected text

    @property
    def expected(self) -> int:
        return self.matched + len(self.missed)

    @property
    def perfect(self) -> bool:
        return (not self.false_positives and not self.missed and not self.duplicates
                and not self.violations and self.located == self.matched)

    def as_dict(self) -> dict[str, Any]:
        return {
            "id": self.id, "category": self.category,
            "expected": self.expected, "produced": len(self.produced),
            "matched": self.matched, "located": self.located,
            "false_positives": len(self.false_positives), "missed": len(self.missed),
            "duplicates": self.duplicates, "violations": len(self.violations),
            "perfect": self.perfect,
        }


@dataclass
class RegressionReport:
    """Outcome of comparing a report against a checked-in baseline."""

    ok: bool
    regressions: list[str] = field(default_factory=list)


def load_corpus(corpus_dir: str | Path | None = None) -> list[dict[str, Any]]:
    """Load every ``*.json`` case in the corpus dir, sorted by filename (deterministic)."""
    directory = Path(corpus_dir) if corpus_dir else DEFAULT_CORPUS_DIR
    cases = []
    for path in sorted(directory.glob("*.json")):
        case = json.loads(path.read_text())
        case.setdefault("_source", path.name)
        cases.append(case)
    return cases


def _build_pipeline(case: dict[str, Any]):
    """Construct the (pr, files, config, github-stub) inputs of one deterministic run."""
    pr = PullRequest.from_api(case["pr"])
    files = [ChangedFile(filename=f["filename"], status=f["status"], additions=f["additions"],
                         deletions=f["deletions"], patch=f.get("patch"))
             for f in case.get("files", [])]
    pr.files = files  # from_api() does not carry files; the runner attaches them in production
    user_cfg = dict(OFFLINE_CONFIG_OVERRIDE)
    user_cfg.update(case.get("config") or {})
    cfg = parse_config_dict(user_cfg)
    return pr, files, cfg, StubGitHub(case)


def run_case(case: dict[str, Any]) -> CaseResult:
    """Execute the deterministic pipeline on one case and score it against expectations."""
    pr, files, cfg, gh = _build_pipeline(case)
    ctx = Context(pr=pr, gh=gh, cfg=cfg, shared={})
    findings = run_checks(ctx)

    payload = case.get("llm_response")
    if payload is not None:
        rc = cfg.check("llm_review")
        blocked = any(f.blocking for f in findings)
        # mirror the production gate: model review runs only when nothing blocks yet
        if not (rc.get("only_when_clean", True) and blocked):
            findings.extend(validate_review(payload, pr, files, rc))

    return _score(case, findings)


def _identity_match(finding: Finding, expectation: dict[str, Any]) -> bool:
    if finding.check != expectation.get("check"):
        return False
    expected_path = expectation.get("path")
    if expected_path is not None and finding.path != expected_path:
        return False
    expected_sev = expectation.get("severity")
    if expected_sev is not None and finding.severity != expected_sev:
        return False
    return True


def _location_hit(finding: Finding, expectation: dict[str, Any]) -> bool:
    """True when a produced line falls inside the expected range (or none is given)."""
    if "line" not in expectation or finding.line is None:
        return True
    low = expectation.get("start_line", expectation["line"])
    high = expectation["line"]
    candidates = {finding.line}
    if finding.start_line is not None:
        candidates.update(range(finding.start_line, max(finding.line or 0, finding.start_line) + 1))
    return any(low <= n <= high for n in candidates)


def _violation(finding: Finding, forbidden: list[str]) -> str | None:
    text = " ".join(str(part) for part in (
        finding.title, finding.detail, finding.key, finding.suggestion, finding.recommendation)
        if part).casefold()
    for needle in forbidden:
        if needle.casefold() in text:
            return needle
    return None


def _score(case: dict[str, Any], findings: list[Finding]) -> CaseResult:
    result = CaseResult(id=case["id"], category=case["category"], produced=findings)
    expectations = case.get("expected_findings", [])
    forbidden = [str(s) for s in case.get("forbidden", [])]

    used = [False] * len(findings)
    pairs: list[tuple[Finding, dict[str, Any]]] = []
    for expectation in expectations:
        for i, finding in enumerate(findings):
            if not used[i] and _identity_match(finding, expectation):
                used[i] = True
                pairs.append((finding, expectation))
                break

    result.matched = len(pairs)
    result.located = sum(1 for f, e in pairs if _location_hit(f, e))
    result.false_positives = [f.key or f.title for i, f in enumerate(findings) if not used[i]]
    matched_expectations = {id(e) for _, e in pairs}
    result.missed = [f"{e.get('check')}@{e.get('path') or '-'}" for e in expectations
                     if id(e) not in matched_expectations]
    result.duplicates = len(findings) - len({f.key for f in findings})
    for finding in findings:
        needle = _violation(finding, forbidden)
        if needle is not None:
            result.violations.append(f"{finding.check}: contains {needle!r}")
    return result


def evaluate(corpus_dir: str | Path | None = None) -> dict[str, Any]:
    """Run every corpus case and return the aggregate report dict (JSON-safe, no timestamps)."""
    cases = load_corpus(corpus_dir)
    results = [run_case(case) for case in cases]

    scopes: dict[str, list[CaseResult]] = {"overall": results}
    for result in results:
        scopes.setdefault(result.category, []).append(result)

    categories_out: dict[str, Any] = {}
    for name, scope in sorted(scopes.items()):
        tp = sum(r.matched for r in scope)
        fp = sum(len(r.false_positives) for r in scope)
        fn = sum(len(r.missed) for r in scope)
        produced = sum(len(r.produced) for r in scope)
        located = sum(r.located for r in scope)
        duplicates = sum(r.duplicates for r in scope)
        clean_cases = [r for r in scope if r.expected == 0]
        categories_out[name] = {
            "cases": len(scope),
            "expected_findings": tp + fn,
            "produced_findings": produced,
            "precision": _ratio(tp, produced),
            "recall": _ratio(tp, tp + fn, default=1.0),
            "false_positive_rate": _ratio(fp, produced),
            "location_accuracy": _ratio(located, tp, default=1.0),
            "duplicate_rate": _ratio(duplicates, produced),
            "clean_case_false_positive_rate": (
                sum(1 for r in clean_cases if r.produced) / len(clean_cases) if clean_cases else 0.0),
            "violations": sum(len(r.violations) for r in scope),
        }

    return {
        "schema_version": SCHEMA_VERSION,
        "engine_version": __version__,
        "corpus_version": CORPUS_VERSION,
        "mode": "deterministic",
        "provider": None,  # a live-provider runner would record the model id here
        "categories": {k: v for k, v in categories_out.items() if k != "overall"},
        "overall": categories_out["overall"],
        "cases": [r.as_dict() for r in results],
    }


def _ratio(numerator: int, denominator: int, default: float = 0.0) -> float:
    return numerator / denominator if denominator else default


def compare_reports(baseline: dict[str, Any], current: dict[str, Any],
                    tolerance: float = 0.0) -> RegressionReport:
    """Flag metrics that moved beyond ``tolerance`` (absolute) against the baseline."""
    regressions: list[str] = []
    for version_key in ("schema_version", "corpus_version"):
        if baseline.get(version_key) != current.get(version_key):
            regressions.append(f"{version_key} changed: {baseline.get(version_key)!r} -> "
                               f"{current.get(version_key)!r}")

    scopes = [("overall", baseline.get("overall") or {}, current.get("overall") or {})]
    base_cats, cur_cats = baseline.get("categories") or {}, current.get("categories") or {}
    for name in sorted(set(base_cats) | set(cur_cats)):
        if name not in base_cats or name not in cur_cats:
            regressions.append(f"category {name!r} present on only one side")
            continue
        scopes.append((name, base_cats[name], cur_cats[name]))

    for scope_name, base_scope, cur_scope in scopes:
        for metric in sorted(set(base_scope) | set(cur_scope)):
            if not isinstance(base_scope.get(metric), (int, float)) \
                    or not isinstance(cur_scope.get(metric), (int, float)):
                continue
            before, after = float(base_scope[metric]), float(cur_scope[metric])
            if metric in LOWER_IS_BETTER:
                worsened = after > before + tolerance
            else:
                worsened = after < before - tolerance
            if worsened:
                regressions.append(f"{scope_name}.{metric} regressed: {before:.4f} -> {after:.4f}")

    return RegressionReport(ok=not regressions, regressions=regressions)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="python -m prbot.reveval",
        description="Deterministic review-quality evaluation (no network, no credentials).")
    parser.add_argument("--corpus", default=None, help="corpus directory (default: evals/corpus)")
    parser.add_argument("--json-out", default=None, help="write the JSON report to this path")
    parser.add_argument("--baseline", default=None,
                        help="compare against a baseline report; exit nonzero on regression")
    parser.add_argument("--tolerance", type=float, default=0.0,
                        help="absolute metric slack allowed before a regression is flagged")
    parser.add_argument("--list-categories", action="store_true",
                        help="print the corpus categories and exit")
    args = parser.parse_args(argv)

    if args.list_categories:
        seen = sorted({case["category"] for case in load_corpus(args.corpus)})
        print("\n".join(seen))
        return 0

    report = evaluate(args.corpus)
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.json_out:
        out_path = Path(args.json_out)
        out_path.write_text(text)
        print(f"wrote {out_path}")
    else:
        sys.stdout.write(text)

    if args.baseline:
        baseline = json.loads(Path(args.baseline).read_text())
        verdict = compare_reports(baseline, report, args.tolerance)
        for regression in verdict.regressions:
            print(f"regression: {regression}", file=sys.stderr)
        return 0 if verdict.ok else 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
