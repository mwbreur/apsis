"""Command line entry point.

  prbot review OWNER/REPO NUMBER   review one PR
  prbot sweep OWNER/REPO           review every open PR (backlog mode), optional markdown report
  prbot event                      GitHub Actions entry (privileged; never runs PR code)
  prbot prepare OWNER/REPO NUMBER  analysis job, step 1: PR data + git objects (read-only token)
  prbot analyze                    analysis job, step 2: run the repo's tools (no secrets)
  prbot config [FILE]              print the merged configuration
  prbot llm-check                  test the configured LLM endpoint (read-only)
  prbot pins                       pip specs for the repo's pinned lint tools
"""

from __future__ import annotations

import argparse
import json
import logging
import os
import re
import subprocess
import sys
from urllib.parse import urlsplit
from uuid import uuid4

import yaml

from . import __version__, analyzer, apsis_env
from .commands import handle_comment
from .config import load_config, parse_config
from .audit import append_event, export_events, make_event
from .policy import resolve_profiles
from .github import ConfigurationError, GitHub, GitHubError
from .runner import render_report, review_pr, sweep
from .workspace import server_url

log = logging.getLogger("prbot")
DEFAULT_CATCH_UP_LIMIT = 20


def _git_credentials(repo: str, workspace: str | None) -> tuple[str, str]:
    """Get the repository's HTTPS credential without prompting or printing its contents."""
    origin = urlsplit(server_url())
    if (origin.scheme != "https" or not origin.hostname or origin.username is not None
            or origin.path or origin.query or origin.fragment):
        raise ValueError("Git credentials require an HTTPS GitHub server URL.")
    if not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9_.-]+", repo) or repo.endswith(("/.", "/..")):
        raise ValueError("Specify the GitHub repository as OWNER/REPO.")
    public_github = origin.netloc.lower() == "github.com"
    api = "https://api.github.com" if public_github else f"https://{origin.netloc}/api/v3"
    graphql = api + "/graphql" if public_github else api.removesuffix("/v3") + "/graphql"
    if (os.environ.get("GITHUB_API_URL", api).rstrip("/") != api
            or os.environ.get("GITHUB_GRAPHQL_URL", graphql).rstrip("/") != graphql):
        raise ValueError("The GitHub API URLs must match the Git server to use its stored credential.")
    env = dict(os.environ, GIT_TERMINAL_PROMPT="0")
    env.pop("GITHUB_TOKEN", None)
    env.pop("GH_TOKEN", None)
    prompt = f"protocol=https\nhost={origin.netloc}\npath={repo}.git\n\n"
    try:
        result = subprocess.run(
            ["git", "-c", "credential.interactive=false", "credential", "fill"],
            cwd=workspace, env=env, input=prompt, text=True, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, timeout=10, check=True,
        )
    except (OSError, subprocess.SubprocessError):
        raise ValueError("No stored Git credential for this repository. Sign in with a Git credential helper "
                         "or set GITHUB_TOKEN.") from None
    fields = dict(line.split("=", 1) for line in result.stdout.splitlines() if "=" in line)
    token = fields.get("password")
    if not token:
        raise ValueError("The Git credential helper did not return a token for this repository.")
    return token, api


def _print_result(res: dict, verbose: bool) -> None:
    head = f"#{res.get('number')} {res.get('title', '')}"
    if res.get("skipped"):
        print(f"{head}: skipped ({res['skipped']})")
    elif res.get("error"):
        print(f"{head}: ERROR {res['error']}")
    elif res.get("pushed"):
        print(f"{head}: pushed fixes for {', '.join(res.get('fixed', []))}")
    else:
        status = "READY" if res.get("ready") else "WAITING" if res.get("status") == "pending" else "NEEDS CHANGES"
        waiting = "; waiting for " + ", ".join(res["waiting_on"]) if res.get("waiting_on") else ""
        print(f"{head}: {status} ({res.get('blocking', 0)} blocking, {res.get('advisory', 0)} advisory{waiting})")
    if verbose and res.get("body"):
        print("-" * 72 + "\n" + res["body"] + "\n" + "-" * 72)


def _local_analyzer(gh: GitHub, workspace: str | None, enabled: bool):
    """A callback that runs the repo's linters on this machine (local CLI use only). review_pr
    calls it only for PRs it is actually going to review (not skipped, not unchanged)."""
    if not workspace or not enabled:
        return None
    from .workspace import Workspace

    def run(pr, cfg):
        if pr.is_fork:
            log.warning("running the repo's tools on fork PR #%s on this machine; only tools that do not "
                        "execute PR code are used, but prefer a disposable clone", pr.number)
        if not Workspace(workspace, token=gh.token).fetch_pr(pr):
            return None
        try:
            return analyzer.analyze(pr, cfg, workspace)
        except analyzer.AnalysisFailed as e:
            log.warning("%s", e)
            return None
        except analyzer.WorkspaceDirty as e:
            log.error("%s", e)
            raise SystemExit(2) from None

    return run


def _record_audit(path: str | None, gh: GitHub, results: list[dict]) -> None:
    if not path:
        return
    run_id = str(uuid4())
    for result in results:
        repo = result.get("repo")
        number = result.get("number")
        if not repo or number is None:
            continue
        try:
            pr = gh.get_pr(repo, number, with_files=False)
            head_sha = pr.head_sha
        except Exception:
            head_sha = None
        append_event(path, make_event(repo, number, head_sha, result, __version__, run_id,
                                     policy=result.get("policy")))


def cmd_review(args, gh: GitHub) -> int:
    res = review_pr(gh, args.repo, args.number, workspace=args.workspace, force=args.force,
                    include_drafts=args.force or args.fresh_model, force_fix=args.fix, fresh_model=args.fresh_model,
                    analyze_fn=_local_analyzer(gh, args.workspace, not args.no_lint))
    _record_audit(args.audit_log, gh, [res])
    _print_result(res, verbose=args.dry_run or args.verbose)
    _write_exports(args, gh, res)
    return 1 if res.get("error") else 0


def _write_exports(args, gh: GitHub, res: dict) -> None:
    """Write the --json-out / --sarif-out artifacts from this review's findings (issue #51)."""
    json_out = getattr(args, "json_out", None)
    sarif_out = getattr(args, "sarif_out", None)
    if not json_out and not sarif_out:
        return
    from .export import RunMeta, findings_to_json, sarif_from_findings, write_json_file

    head_sha = None
    try:
        head_sha = gh.get_pr(args.repo, args.number, with_files=False).head_sha
    except Exception as exc:
        log.warning("could not fetch the PR head SHA for export: %s", exc)
    meta = RunMeta(repo=args.repo, number=args.number, head_sha=head_sha)
    findings = res.get("findings") or []
    if json_out:
        write_json_file(json_out, findings_to_json(findings, meta))
        print(f"wrote {json_out}")
    if sarif_out:
        write_json_file(sarif_out, sarif_from_findings(findings, meta))
        print(f"wrote {sarif_out}")


def cmd_sweep(args, gh: GitHub) -> int:
    results = sweep(gh, args.repo, limit=args.limit, workspace=args.workspace, force=args.force,
                    on_result=lambda r: _print_result(r, verbose=args.verbose),
                    analyze_fn=_local_analyzer(gh, args.workspace, not args.no_lint))
    _record_audit(args.audit_log, gh, results)
    if args.report:
        with open(args.report, "w", encoding="utf-8") as fh:
            fh.write(render_report(args.repo, results))
        print(f"wrote {args.report}")
    return 1 if any(r.get("error") for r in results) else 0


def cmd_prepare(args, gh: GitHub) -> int:
    """Analysis job, step 1 (read-only token): PR data + config + git objects, no code runs."""
    data = analyzer.prepare(gh, args.repo, args.number, args.workspace or ".")
    with open(args.out, "w", encoding="utf-8", errors="surrogateescape") as fh:
        json.dump(data, fh)
    print(f"wrote {args.out} (fetched: {data['fetched']})")
    return 0 if data["fetched"] else 2


def cmd_analyze(args, gh) -> int:
    """Analysis job, step 2 (no token): run the repo's tools on the PR head, write analysis.json."""
    for var in ("GITHUB_TOKEN", "GH_TOKEN", "ACTIONS_RUNTIME_TOKEN", "ACTIONS_ID_TOKEN_REQUEST_TOKEN"):
        if os.environ.get(var):
            log.error("%s is set; run `prbot analyze` in a step without secrets", var)
            return 2
    for name in ("PUSH_TOKEN", "CHECKS_TOKEN", "USER_REVIEW_TOKEN", "LLM_API_KEY"):
        if apsis_env(name):
            log.error("APSIS_%s is set; run `apsis analyze` in a step without secrets", name)
            return 2
    data = analyzer.read_analysis_file(args.pr_json)
    if data.get("fetched") is False:
        log.error("Could not fetch the base and head commits for analysis.")
        return 2
    pr, cfg = analyzer.load_prepared(data)
    try:
        result = analyzer.analyze(pr, cfg, args.workspace or ".")
    except (analyzer.WorkspaceDirty, analyzer.AnalysisFailed) as e:
        log.error("%s", e)
        return 2
    with open(args.out, "w", encoding="utf-8", errors="surrogateescape") as fh:
        json.dump(result, fh)
    print(f"wrote {args.out}: {len(result['findings'])} finding(s)")
    return 0


def _event_prs(gh: GitHub, repo: str, run: dict) -> list[int]:
    """Open PRs in THIS repo whose head is the workflow run's commit."""
    numbers = [p["number"] for p in run.get("pull_requests") or []
               if ((p.get("base") or {}).get("repo") or {}).get("name") == repo.split("/")[-1]
               and ((p.get("base") or {}).get("repo") or {}).get("url", "").endswith(f"/repos/{repo}")]
    if not numbers and run.get("head_sha") and run.get("head_branch"):
        head_repo = (run.get("head_repository") or {}).get("full_name")
        if head_repo and "/" in head_repo:
            head_ref = run["head_branch"]
            for item in gh.list_open_prs(repo, head=f"{head_repo.split('/', 1)[0]}:{head_ref}"):
                head = item.get("head") or {}
                if head.get("sha") == run["head_sha"] and head.get("ref") == head_ref \
                        and ((head.get("repo") or {}).get("full_name") or "").lower() == head_repo.lower():
                    numbers.append(item["number"])
    return numbers


def cmd_event(args, gh: GitHub) -> int:
    name = os.environ.get("GITHUB_EVENT_NAME", "")
    path = os.environ.get("GITHUB_EVENT_PATH")
    repo = os.environ.get("GITHUB_REPOSITORY", "")
    event = {}
    if path and os.path.exists(path):
        try:
            with open(path, encoding="utf-8") as fh:
                event = json.load(fh)
        except (OSError, ValueError) as exc:
            log.error("GITHUB_EVENT_PATH %s is unreadable or not valid JSON: %s", path, exc)
            return 2
    if not isinstance(event, dict):
        log.error("event payload must be a JSON object")
        return 2
    ws = args.workspace
    verbose = args.verbose or args.dry_run

    if name in ("pull_request", "pull_request_target"):
        action = event.get("action")
        if action not in ("opened", "synchronize", "reopened", "ready_for_review", "edited"):
            print(f"ignoring pull_request action {action}")
            return 0
        changes = event.get("changes") or {}
        if action == "edited" and not ({"body", "title", "base"} & set(changes)):
            return 0
        pr = event.get("pull_request") or {}
        number = pr.get("number") if isinstance(pr, dict) else None
        if not isinstance(number, int):
            log.error("pull_request event payload is missing pull_request.number")
            return 2
        res = review_pr(gh, repo, number, workspace=ws, force=action == "edited")
        _print_result(res, verbose)
        return int(bool(res.get("error")))
    elif name == "issue_comment":
        res = handle_comment(gh, event, workspace=ws)
        print(json.dumps({k: v for k, v in res.items() if k not in ("body", "findings")}, default=str))
        return int(bool(res.get("error")))
    elif name == "workflow_run":
        # CI or the analysis job finished: results changed on the same commit, so always re-review
        run = event.get("workflow_run") or {}
        numbers = _event_prs(gh, repo, run)
        if not numbers:
            print(f"No open pull requests matched completed workflow run {run.get('id', 'unknown')}.")
        failed = False
        for number in numbers:
            res = review_pr(gh, repo, number, workspace=ws, force=True)
            _print_result(res, verbose)
            failed = failed or bool(res.get("error"))
        return int(failed)
    elif name in ("schedule", "workflow_dispatch"):
        inputs = event.get("inputs") or {}
        fresh_model = str(inputs.get("fresh_model", "false")).lower() == "true"
        if inputs.get("pr"):
            try:
                pr_number = int(str(inputs["pr"]).strip())
            except ValueError:
                log.error("The 'pr' input must be an integer")
                return 2
            res = review_pr(gh, repo, pr_number, workspace=ws, force=True, include_drafts=True,
                            fresh_model=fresh_model)
            _print_result(res, verbose)
            return int(bool(res.get("error")))
        else:
            if fresh_model:
                log.error("fresh_model requires a pull request number")
                return 2
            try:
                limit = int(inputs.get("limit") or apsis_env("SWEEP_LIMIT") or DEFAULT_CATCH_UP_LIMIT)
                if limit < 1:
                    raise ValueError
            except ValueError:
                log.error("The catch-up limit must be a positive integer")
                return 2
            results = sweep(gh, repo, limit=limit, workspace=ws, on_result=lambda r: _print_result(r, verbose))
            report = render_report(repo, results)
            summary = os.environ.get("GITHUB_STEP_SUMMARY")
            if summary:
                with open(summary, "a", encoding="utf-8") as fh:
                    fh.write(report + "\n")
            return 1 if any(r.get("error") for r in results) else 0
    else:
        print(f"prbot: nothing to do for event {name!r}")
    return 0


def cmd_config(args, gh: GitHub | None) -> int:
    repo = getattr(args, "repo", None)
    if repo:
        if gh is None:
            print("config --repo could not open a GitHub client", file=sys.stderr)
            return 2
        if not gh.token:
            print("no GITHUB_TOKEN/GH_TOKEN set; only public repos can be read", file=sys.stderr)
        ref = (getattr(args, "ref", None) or "").strip()
        if not ref:
            print("config --repo needs --ref BRANCH to read the config from", file=sys.stderr)
            return 2
        try:
            cfg = load_config(gh, repo, ref)
        except GitHubError as exc:
            print(f"could not read config for {repo}: {exc}", file=sys.stderr)
            return 2
        print(yaml.safe_dump(dict(cfg), sort_keys=False))
        return 0
    text = None
    if args.file:
        with open(args.file, encoding="utf-8") as fh:
            text = fh.read()
    print(yaml.safe_dump(dict(parse_config(text)), sort_keys=False))
    return 0


def cmd_policy_resolve(args, gh) -> int:
    if getattr(args, "source", None):
        return _policy_source_resolve(args, gh)

    def read(path):
        if not path:
            return None
        with open(path, encoding="utf-8") as fh:
            return fh.read()

    result = resolve_profiles(read(args.organization), read(args.team), read(args.repository))
    rendered = json.dumps(result, indent=2, sort_keys=True) if args.json else yaml.safe_dump(result, sort_keys=False)
    if args.output:
        with open(args.output, "w", encoding="utf-8") as fh:
            fh.write(rendered)
    else:
        print(rendered)
    return 0


def _policy_source_resolve(args, gh) -> int:
    """Resolve trusted policy sources pinned to immutable revisions (issue #53)."""
    from .policy_source import PolicyCache, PolicySourceError, load_trusted_profiles, parse_source_spec

    try:
        specs = [parse_source_spec(spec) for spec in args.source]
    except ValueError as exc:
        log.error("%s", exc)
        return 2
    if gh is None:
        try:
            gh = GitHub(token=None, api_url=None, dry_run=False, checks_token=apsis_env("CHECKS_TOKEN"))
        except ConfigurationError as exc:
            log.error("%s", exc)
            return 2
    cache_dir = os.environ.get("PRBOT_POLICY_CACHE") or os.path.expanduser("~/.cache/apsis/policy")
    try:
        result = load_trusted_profiles(gh, specs, PolicyCache(cache_dir))
    except PolicySourceError as exc:
        log.error("trusted policy unavailable: %s", exc)
        return 2
    rendered = json.dumps(result, indent=2, sort_keys=True) if args.json else yaml.safe_dump(result, sort_keys=False)
    if args.output:
        with open(args.output, "w", encoding="utf-8") as fh:
            fh.write(rendered)
    else:
        print(rendered)
    return 0


def cmd_pins(args, gh) -> int:
    from .tools import python_pins
    print(" ".join(python_pins(args.workspace or ".")))
    return 0


def cmd_llm_check(args, gh: GitHub | None = None) -> int:
    """Check that the configured LLM endpoint can return a tiny JSON answer.

    This is a read-only connection test: it needs no GitHub token and writes
    nothing. The GUI calls it when you press "Test connection".
    """
    from .llm import make_provider, model_for

    cfg = parse_config(None)
    provider = make_provider(cfg)
    if provider is None:
        print(
            "LLM connection failed: no provider configured. Set a provider and base URL/model "
            "in the GUI, or APSIS_LLM_PROVIDER / APSIS_LLM_BASE_URL / APSIS_LLM_REVIEW_MODEL.",
            file=sys.stderr,
        )
        return 2
    model = model_for(cfg, "review_model") or model_for(cfg, "small_model")
    if not model:
        print(
            "LLM connection failed: no review model configured. Set llm.review_model or "
            "APSIS_LLM_REVIEW_MODEL.",
            file=sys.stderr,
        )
        return 2

    schema = {
        "type": "object",
        "properties": {"reply": {"type": "string"}},
        "required": ["reply"],
        "additionalProperties": False,
    }
    data = provider.complete_json(
        model,
        "You are checking an LLM connection.",
        'Reply with JSON: {"reply": "ok"}',
        schema,
        200,
    )
    if not isinstance(data, dict) or "reply" not in data:
        print(
            f"LLM connection failed: {getattr(provider, 'name', 'provider')} did not return valid JSON "
            f"for model {model}",
            file=sys.stderr,
        )
        return 1
    print(f"LLM connection OK ({provider.name}, model {model})")
    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Apsis reviews GitHub pull requests")
    p.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    p.add_argument("--dry-run", action="store_true", help="read from GitHub but write nothing; print comments")
    p.add_argument("-v", "--verbose", action="store_true")
    p.add_argument("--workspace", help="local clone of the repo, used to run linters and fixers")
    p.add_argument("--use-git-credentials", action="store_true",
                   help="use Git's stored HTTPS credential for a local review or sweep")
    sub = p.add_subparsers(dest="cmd", required=True)

    ae = sub.add_parser("audit-export", help="export a local JSONL audit log")
    ae.add_argument("source")
    ae.add_argument("destination")
    ae.add_argument("--format", choices=("json", "csv"), required=True)
    ae.add_argument("--as", dest="principal", metavar="ACTOR[:ROLE]", default=None,
                    help="assert a principal for RBAC-gated export (role defaults to auditor); "
                         "required when PRBOT_RBAC_ENFORCE=1")

    av = sub.add_parser("audit-verify", help="verify audit chain tamper-evidence")
    av.add_argument("--rbac-log", help="RBAC privileged-action hash chain to verify")
    av.add_argument("--events-log", help="review event JSONL log to re-parse and validate")

    r = sub.add_parser("review", help="review one PR")
    r.add_argument("repo")
    r.add_argument("number", type=int)
    r.add_argument("--force", action="store_true", help="re-review even if nothing changed")
    r.add_argument("--fresh-model", action="store_true", help="request new model output for this PR")
    r.add_argument("--fix", action="store_true", help="try to commit automatic fixes")
    r.add_argument("--no-lint", action="store_true", help="do not run the repo's linters locally")
    r.add_argument("--audit-log", help="append secret-free review metadata to a local JSONL file")
    r.add_argument("--json-out", metavar="PATH", help="write versioned findings JSON to this file")
    r.add_argument("--sarif-out", metavar="PATH", help="write SARIF 2.1.0 findings to this file")

    s = sub.add_parser("sweep", help="review all open PRs")
    s.add_argument("repo")
    s.add_argument("--limit", type=int)
    s.add_argument("--force", action="store_true")
    s.add_argument("--report", help="write a markdown backlog report to this file")
    s.add_argument("--no-lint", action="store_true", help="do not run the repo's linters locally")
    s.add_argument("--audit-log", help="append secret-free review metadata to a local JSONL file")

    pp = sub.add_parser("prepare", help="analysis job step 1: fetch PR data and git objects")
    pp.add_argument("repo")
    pp.add_argument("number", type=int)
    pp.add_argument("--out", default="pr.json")

    an = sub.add_parser("analyze", help="analysis job step 2 (no secrets): run the repo's tools")
    an.add_argument("--pr-json", default="pr.json")
    an.add_argument("--out", default=analyzer.ARTIFACT_FILE)

    sub.add_parser("event", help="GitHub Actions entry point")

    policy = sub.add_parser("policy-resolve", help="resolve trusted organization/team/repository policy profiles")
    policy.add_argument("--organization", help="trusted organization profile YAML (local file)")
    policy.add_argument("--team", help="optional trusted team profile YAML")
    policy.add_argument("--repository", help="repository profile YAML")
    policy.add_argument("--output", help="write resolved policy to a file")
    policy.add_argument("--json", action="store_true", help="emit JSON instead of YAML")
    policy.add_argument(
        "--source", action="append", metavar="SPEC",
        help=("fetch a trusted source: label=owner/repo:path[@ref][#pinned_sha] "
              "(repeatable; label is organization, team or repository)"),
    )

    sub.add_parser("pins", help="print pip specs for the repo's pinned lint tools (uses --workspace)")

    sub.add_parser("llm-check", help="test the configured LLM endpoint with a tiny completion")

    c = sub.add_parser("config", help="print the merged config")
    c.add_argument("file", nargs="?")
    c.add_argument("--repo", help="fetch and merge this repo's config from GitHub (OWNER/REPO)")
    c.add_argument("--ref", help="branch/ref to read the config from (required with --repo)")
    return p


def _audit_export_authorization(args) -> int | None:
    """RBAC gate for audit export (issue #54). Returns an exit code, or None to proceed."""
    from .rbac import AuthorizationError, Principal, Role, authorize

    if not getattr(args, "principal", None):
        if os.environ.get("PRBOT_RBAC_ENFORCE") == "1":
            log.error("audit export is RBAC-enforced; re-run with --as ACTOR[:ROLE] asserted by "
                      "the trusted control plane (APSIS_ASSERTION_SOURCE=trusted-service, set by "
                      "the wrapper after server-side identity/role checks)")
            return 2
        log.warning("RBAC not enforced (standalone mode): the export is redacted but not role-checked")
        return None
    actor, _, role_name = args.principal.partition(":")
    try:
        principal = Principal(actor=actor.strip(),
                              role=Role(role_name.strip() or Role.AUDITOR.value),
                              source=os.environ.get("APSIS_ASSERTION_SOURCE", "local-cli"))
        authorize(principal, "export_audit")
    except (ValueError, AuthorizationError) as exc:
        log.error("%s", exc)
        return 2
    return None


def cmd_audit_verify(args) -> int:
    """Verify tamper-evidence of the audit logs (issue #54). Non-zero on any break."""
    from .audit import read_events
    from .rbac import verify_chain

    rc = 0
    checked = 0
    if args.rbac_log:
        try:
            records = verify_chain(args.rbac_log)
            print(f"rbac chain OK: {len(records)} record(s)")
            checked += 1
        except (ValueError, OSError) as exc:
            log.error("rbac chain FAILED: %s", exc)
            rc = 2
    if args.events_log:
        try:
            events = read_events(args.events_log)
            print(f"review event log OK: {len(events)} record(s)")
            checked += 1
        except (ValueError, OSError) as exc:
            log.error("review event log FAILED: %s", exc)
            rc = 2
    if not checked:
        log.error("nothing to verify; pass --rbac-log and/or --events-log")
        return 2
    return rc


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.use_git_credentials and args.cmd not in ("review", "sweep"):
        parser.error("--use-git-credentials is available for review and sweep")
    logging.basicConfig(level=logging.DEBUG if args.verbose else logging.INFO,
                        format="%(levelname)s %(name)s: %(message)s", stream=sys.stderr)
    if args.cmd == "audit-export":
        denied = _audit_export_authorization(args)
        if denied is not None:
            return denied
        count = export_events(args.source, args.destination, args.format)
        print(f"exported {count} audit event(s) to {args.destination}")
        return 0
    if args.cmd == "audit-verify":
        return cmd_audit_verify(args)
    if args.cmd == "llm-check":
        return cmd_llm_check(args)
    if args.cmd == "config":
        gh = None
        if getattr(args, "repo", None):
            try:
                gh = GitHub(dry_run=True)
            except ConfigurationError as exc:
                log.error("%s", exc)
                return 2
        return cmd_config(args, gh)
    if args.cmd == "policy-resolve":
        return cmd_policy_resolve(args, None)
    if args.cmd == "pins":
        return cmd_pins(args, None)
    if args.cmd == "analyze":
        return cmd_analyze(args, None)
    token = api = None
    if args.use_git_credentials:
        try:
            token, api = _git_credentials(args.repo, args.workspace)
        except ValueError as exc:
            log.error("%s", exc)
            return 2
    try:
        gh = GitHub(token=token, api_url=api, dry_run=args.dry_run, checks_token=apsis_env("CHECKS_TOKEN"),
                    using_git_credentials=args.use_git_credentials)
    except ConfigurationError as exc:
        log.error("%s", exc)
        return 2
    if not gh.token:
        log.warning("no GITHUB_TOKEN/GH_TOKEN set; only public repos can be read and nothing can be written")
    handler = {"review": cmd_review, "sweep": cmd_sweep, "event": cmd_event, "prepare": cmd_prepare}[args.cmd]
    return handler(args, gh)


if __name__ == "__main__":
    sys.exit(main())
