"""Issue #55: provider health, request/token budgets, bounded retries and predictable fallback.

Every HTTP interaction goes through a stubbed ``_post`` (no network); every backoff delay goes
through an injected fake sleep and a deterministic jitter source, so tests never really wait.
"""

from __future__ import annotations

import urllib.error
from types import SimpleNamespace

import pytest

from prbot import analyzer, config, llm
from prbot.models import ChangedFile

from .fakes import FakeGitHub, pr_data

REPO = "acme/widget"
PATH = "src/stats.py"
API_KEY = "fake-secret-key-12345"
ENDPOINT = "http://endpoint.invalid/v1"


@pytest.fixture(autouse=True)
def _clean_env(monkeypatch):
    for name in ("APSIS_LLM_PROVIDER", "PRBOT_LLM_PROVIDER",
                 "APSIS_LLM_BASE_URL", "PRBOT_LLM_BASE_URL",
                 "APSIS_LLM_API_KEY", "PRBOT_LLM_API_KEY",
                 "APSIS_LLM_SMALL_MODEL", "PRBOT_LLM_SMALL_MODEL",
                 "APSIS_LLM_REVIEW_MODEL", "PRBOT_LLM_REVIEW_MODEL",
                 "ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"):
        monkeypatch.delenv(name, raising=False)


@pytest.fixture(autouse=True)
def _reset_health():
    llm._LAST_HEALTH = None
    yield
    llm._LAST_HEALTH = None


# --------------------------------------------------------------------------- helpers

def http_error(code):
    return urllib.error.HTTPError(f"{ENDPOINT}/chat/completions", code, "err", {}, None)


def completion(content, usage=None, finish="stop"):
    data = {"choices": [{"message": {"role": "assistant", "content": content}, "finish_reason": finish}]}
    if usage is not None:
        data["usage"] = usage
    return data


TRIAGE_REPLY = '{"change_type": "feature", "risk": "medium", "description_matches_diff": true, "mismatch_note": ""}'


def schema_aware_post(body):
    """A healthy endpoint: answers triage and review prompts with valid JSON."""
    system = body["messages"][0]["content"]
    if '"change_type"' in system:
        return completion(TRIAGE_REPLY)
    return completion('{"findings": []}')


def make_provider(post=None, **kw):
    kw.setdefault("max_attempts", 3)
    provider = llm.OpenAICompatibleProvider(ENDPOINT, api_key=API_KEY, **kw)
    delays: list[float] = []
    provider._sleep = delays.append  # injected: records backoff instead of really sleeping
    provider.delays = delays
    provider._post = post if post is not None else schema_aware_post
    return provider


# --------------------------------------------------------------------------- bounded retries and backoff

def test_transient_failures_are_retried_a_bounded_number_of_times():
    calls = []

    def flaky():
        calls.append(1)
        raise llm.TransientProviderError("HTTP 503")

    delays: list[float] = []
    with pytest.raises(llm.TransientProviderError):
        llm.call_with_retries(flaky, attempts=3, sleep=delays.append)
    assert len(calls) == 3                      # first attempt + exactly two retries
    assert len(delays) == 2                     # a delay between attempts, never after the last


def test_backoff_doubles_per_attempt_and_is_capped_deterministically(monkeypatch):
    bounds: list[tuple[float, float]] = []
    monkeypatch.setattr(llm.random, "uniform", lambda lo, hi: (bounds.append((lo, hi)), hi)[1])

    def always_transient():
        raise llm.TransientProviderError("HTTP 429")

    delays: list[float] = []
    with pytest.raises(llm.TransientProviderError):
        llm.call_with_retries(always_transient, attempts=4, base_delay=0.5, max_delay=2.0,
                              sleep=delays.append)
    # jitter is sampled uniformly in [0, min(max_delay, base * 2**attempt)]
    assert bounds == [(0.0, 0.5), (0.0, 1.0), (0.0, 2.0)]  # 0.5 -> 1.0 -> capped at 2.0
    assert delays == [0.5, 1.0, 2.0]


def test_permanent_errors_are_never_retried():
    calls = []

    def bad_credentials():
        calls.append(1)
        raise llm.PermanentProviderError("HTTP 401", status_code=401)

    delays: list[float] = []
    with pytest.raises(llm.PermanentProviderError):
        llm.call_with_retries(bad_credentials, attempts=5, sleep=delays.append)
    assert len(calls) == 1
    assert delays == []


@pytest.mark.parametrize("code", [408, 429, 500, 502, 503])
def test_transient_http_statuses_are_classified_as_retryable(code):
    provider = make_provider(post=lambda body: (_ for _ in ()).throw(http_error(code)))
    with pytest.raises(llm.TransientProviderError) as excinfo:
        provider._classify_post({"model": "m"})
    assert excinfo.value.status_code == code


@pytest.mark.parametrize("code", [400, 401, 403, 404, 422])
def test_permanent_http_statuses_are_not_retryable(code):
    provider = make_provider(post=lambda body: (_ for _ in ()).throw(http_error(code)))
    with pytest.raises(llm.PermanentProviderError) as excinfo:
        provider._classify_post({"model": "m"})
    assert excinfo.value.status_code == code


def test_timeouts_and_connection_errors_are_transient():
    provider = make_provider(post=lambda body: (_ for _ in ()).throw(TimeoutError("timed out")))
    with pytest.raises(llm.TransientProviderError):
        provider._classify_post({"model": "m"})
    provider = make_provider(post=lambda body: (_ for _ in ()).throw(urllib.error.URLError("refused")))
    with pytest.raises(llm.TransientProviderError):
        provider._classify_post({"model": "m"})


def test_timeout_from_the_endpoint_is_retried_then_reported_as_a_failure():
    posts = []

    def timeout(body):
        posts.append(body)
        raise TimeoutError("read timed out")

    provider = make_provider(post=timeout, max_attempts=3)
    result = provider.complete_json("model", "sys", "user", {"type": "object"}, 100)
    assert result is None
    assert len(posts) == 3                       # bounded: first attempt + two retries
    assert len(provider.delays) == 2             # slept between attempts, never after the last
    assert isinstance(provider.last_failure, llm.TransientProviderError)


def test_429_is_retried_and_the_typed_failure_surfaces():
    posts = []

    def rate_limited(body):
        posts.append(body)
        raise http_error(429)

    provider = make_provider(post=rate_limited, max_attempts=3)
    assert provider.complete_json("model", "sys", "user", {"type": "object"}, 100) is None
    assert len(posts) == 3
    assert provider.last_failure.status_code == 429


def test_invalid_credentials_are_reported_without_any_retry():
    posts = []

    def unauthorized(body):
        posts.append(body)
        raise http_error(401)

    provider = make_provider(post=unauthorized, max_attempts=5)
    assert provider.complete_json("model", "sys", "user", {"type": "object"}, 100) is None
    assert len(posts) == 1                       # a permanent failure is never retried
    assert isinstance(provider.last_failure, llm.PermanentProviderError)
    assert provider.last_failure.status_code == 401


def test_max_attempts_for_normalizes_configuration():
    assert llm.max_attempts_for(None) == llm.MAX_RETRIES + 1
    assert llm.max_attempts_for(0) == 1          # zero retries means a single attempt
    assert llm.max_attempts_for(2) == 3
    assert llm.max_attempts_for(-5) == 1
    assert llm.max_attempts_for("not-a-number") == llm.MAX_RETRIES + 1


# --------------------------------------------------------------------------- budgets

def test_retries_cannot_silently_exceed_the_request_budget():
    budget = llm.Budget(max_requests=2)
    calls = []

    def always_transient():
        calls.append(1)
        raise llm.TransientProviderError("HTTP 503")

    delays: list[float] = []
    with pytest.raises(llm.BudgetExceeded):
        llm.call_with_retries(always_transient, budget=budget, attempts=9, sleep=delays.append)
    assert len(calls) == 2                       # the budget stopped further attempts, not retries
    assert budget.requests_used == 2
    assert len(delays) == 2                      # a sleep before each blocked attempt, none after


def test_retries_cannot_exceed_the_budget_mid_flight_at_the_http_layer():
    posts = []

    def rate_limited(body):
        posts.append(body)
        raise http_error(429)

    provider = make_provider(post=rate_limited, max_attempts=5)
    provider.budget = llm.Budget(max_requests=1)
    with pytest.raises(llm.BudgetExceeded):
        provider.complete_json("model", "sys", "user", {"type": "object"}, 100)
    assert len(posts) == 1                       # only the attempts the budget paid for were made
    assert provider.budget.requests_used == 1


def test_json_mode_fallback_call_consumes_budget_too():
    posts = []

    def reject_json_mode(body):
        posts.append(body)
        if "response_format" in body:
            raise http_error(422)
        return completion('{"findings": []}')

    provider = make_provider(post=reject_json_mode, max_attempts=1)
    provider.budget = llm.Budget(max_requests=2)
    result = provider.complete_json("model", "sys", "user", {"type": "object"}, 100)
    assert result == {"findings": []}            # the fallback succeeded within budget
    assert len(posts) == 2                       # both the rejected call and the fallback counted
    assert provider.budget.requests_used == 2
    assert provider.json_mode is False           # remembered for later requests


def test_fallback_call_cannot_squeeze_past_an_exhausted_budget():
    posts = []

    def reject_json_mode(body):
        posts.append(body)
        raise http_error(422)  # always rejects, so the fallback can never succeed either

    provider = make_provider(post=reject_json_mode, max_attempts=1)
    provider.budget = llm.Budget(max_requests=1)
    with pytest.raises(llm.BudgetExceeded):
        provider.complete_json("model", "sys", "user", {"type": "object"}, 100)
    assert len(posts) == 1                       # the fallback was never sent: budget exhausted
    assert provider.budget.requests_used == 1


def test_request_budget_boundaries():
    budget = llm.Budget(max_requests=2)
    budget.use_request()
    budget.use_request()
    with pytest.raises(llm.BudgetExceeded):
        budget.use_request()
    assert budget.requests_used == 2             # the refused attempt did not increment usage


def test_token_budget_only_counts_provider_reported_usage():
    budget = llm.Budget(max_tokens=100)
    assert llm.record_usage(budget, None) is None            # no usage reported: nothing counted
    assert budget.tokens_used == 0
    assert llm.record_usage(budget, {"total_tokens": "lots"}) is None
    assert budget.tokens_used == 0
    llm.record_usage(budget, {"input_tokens": 30, "output_tokens": 20})
    assert budget.tokens_used == 50
    llm.record_usage(budget, {"total_tokens": 40, "prompt_tokens": 999, "completion_tokens": 999})
    assert budget.tokens_used == 90                          # reported total wins; unknown fields ignored


def test_token_cap_raises_instead_of_being_silently_exceeded():
    budget = llm.Budget(max_tokens=50)
    with pytest.raises(llm.BudgetExceeded):
        llm.record_usage(budget, {"total_tokens": 80})


def test_provider_reports_openai_style_usage_as_estimates_only():
    posts_seen = []

    def post_with_usage(body):
        posts_seen.append(body)
        return completion(TRIAGE_REPLY, usage={"prompt_tokens": 120, "completion_tokens": 30})

    provider = make_provider(post=post_with_usage)
    provider.budget = llm.Budget()
    result = provider.complete_json("model", "sys", "user", llm.TRIAGE_SCHEMA, 2000)
    assert result["change_type"] == "feature"
    # only the fields the provider reported survive, normalized to one vocabulary
    assert provider.last_usage == {"input_tokens": 120, "output_tokens": 30}
    assert provider.budget.tokens_used == 150


def test_token_cap_enforced_on_a_real_provider_call():
    def post_with_usage(body):
        return completion(TRIAGE_REPLY, usage={"total_tokens": 500})

    provider = make_provider(post=post_with_usage)
    provider.budget = llm.Budget(max_tokens=100)
    with pytest.raises(llm.BudgetExceeded):
        provider.complete_json("model", "sys", "user", llm.TRIAGE_SCHEMA, 2000)


def test_normalize_usage_rejects_garbage():
    assert llm.normalize_usage(None) is None
    assert llm.normalize_usage("not a dict") is None
    assert llm.normalize_usage({}) is None
    assert llm.normalize_usage({"input_tokens": True, "output_tokens": -5}) is None
    assert llm.normalize_usage({"total_tokens": 0}) == {"total_tokens": 0}


def test_anthropic_budget_exceeded_is_never_masked_as_a_transient_failure():
    """A spent budget must surface as BudgetExceeded, not be swallowed into last_failure."""

    class FakeAnthropic:
        class AuthenticationError(Exception):
            pass

        class PermissionError(Exception):
            pass

        class BadRequestError(Exception):
            pass

        class APIStatusError(Exception):
            pass

        class RateLimitError(Exception):
            pass

        class APIConnectionError(Exception):
            pass

        class APITimeoutError(Exception):
            pass

    provider = llm.AnthropicProvider.__new__(llm.AnthropicProvider)
    provider.anthropic = FakeAnthropic
    provider.client = SimpleNamespace(messages=SimpleNamespace(stream=None))
    provider.effort = "medium"
    provider.use_fallbacks = False
    provider.max_attempts = 3
    provider.retry_base_delay = 0.5
    provider.retry_max_delay = 8.0
    provider.budget = llm.Budget(max_requests=0)  # nothing may be spent

    with pytest.raises(llm.BudgetExceeded):
        provider.complete_json("model", "sys", "user", {"type": "object"}, 100)
    assert provider.last_failure is None          # not recorded as a transient failure


def test_anthropic_auth_errors_are_not_retried():
    class FakeAnthropic:
        class AuthenticationError(Exception):
            pass

        class PermissionError(Exception):
            pass

        class BadRequestError(Exception):
            pass

        class APIStatusError(Exception):
            pass

        class RateLimitError(Exception):
            pass

        class APIConnectionError(Exception):
            pass

        class APITimeoutError(Exception):
            pass

    calls = []

    def stream(**kw):
        calls.append(kw)
        raise FakeAnthropic.AuthenticationError("invalid key")

    provider = llm.AnthropicProvider.__new__(llm.AnthropicProvider)
    provider.anthropic = FakeAnthropic
    provider.client = SimpleNamespace(messages=SimpleNamespace(stream=stream))
    provider.effort = "medium"
    provider.use_fallbacks = False
    provider.max_attempts = 4
    provider.retry_base_delay = 0.5
    provider.retry_max_delay = 8.0

    assert provider.complete_json("model", "sys", "user", {"type": "object"}, 100) is None
    assert len(calls) == 1                        # one attempt only, no backoff sleeps
    assert isinstance(provider.last_failure, llm.PermanentProviderError)


# --------------------------------------------------------------------------- health telemetry

def test_health_record_holds_outcome_latency_and_error_class_only():
    secret_prompt = "SECRET-PROMPT-CONTENT diff of src/stats.py"
    error = RuntimeError(f"{secret_prompt} used key {API_KEY}")
    record = llm.record_health("unavailable", latency=0.1234, error=error)
    assert record == {"outcome": "unavailable", "latency_ms": 123, "error_class": "RuntimeError"}
    serialized = str(llm.get_health())
    assert secret_prompt not in serialized
    assert API_KEY not in serialized


def test_health_record_without_error_or_latency():
    record = llm.record_health("ok")
    assert record == {"outcome": "ok", "latency_ms": None, "error_class": None}
    assert llm.get_health() is not record         # a copy; mutating it cannot corrupt the record


@pytest.mark.parametrize(("error", "expected"), [
    (llm.PermanentProviderError("x", status_code=401), "auth-failed"),
    (llm.PermanentProviderError("x", status_code=403), "auth-failed"),
    (llm.PermanentProviderError("x", status_code=404), "unavailable"),
    (llm.TransientProviderError("x", status_code=429), "rate-limited"),
    (llm.TransientProviderError("x", status_code=503), "unavailable"),
    (TimeoutError("timed out"), "unavailable"),
])
def test_health_outcome_vocabulary(error, expected):
    assert llm.health_outcome(error) == expected


def test_probe_reports_ok_without_consuming_review_budget(monkeypatch):
    clock = iter([100.0, 100.25])
    monkeypatch.setattr(llm.time, "monotonic", lambda: next(clock))

    def healthy(body):
        return completion('{"reply": "ok"}')

    provider = make_provider(post=healthy)
    budget = llm.Budget(max_requests=3)
    provider.budget = budget
    health = llm.probe_provider(provider, "model")
    assert health == {"outcome": "ok", "latency_ms": 250, "error_class": None}
    assert provider.budget is budget              # the probe left the review budget untouched...
    assert budget.requests_used == 0              # ...and did not spend a request on the probe


def test_probe_reports_auth_failure_and_keeps_secrets_out_of_telemetry():
    def unauthorized(body):
        raise http_error(401)

    provider = make_provider(post=unauthorized, max_attempts=5)
    health = llm.probe_provider(provider, "model")
    assert health["outcome"] == "auth-failed"
    assert health["error_class"] == "PermanentProviderError"
    serialized = str(health)
    assert API_KEY not in serialized
    assert "You are checking an LLM connection." not in serialized


def test_probe_reports_unavailable_when_the_endpoint_times_out(monkeypatch):
    clock = iter([10.0, 10.5])
    monkeypatch.setattr(llm.time, "monotonic", lambda: next(clock))

    def timeout(body):
        raise TimeoutError("read timed out")

    provider = make_provider(post=timeout, max_attempts=2)
    health = llm.probe_provider(provider, "model")
    assert health == {"outcome": "unavailable", "latency_ms": 500, "error_class": "TransientProviderError"}


def test_probe_never_raises_even_on_unexpected_errors():
    def boom(body):
        raise RuntimeError(f"unexpected {API_KEY}")

    provider = make_provider(post=boom)
    health = llm.probe_provider(provider, "model")  # reports, does not raise
    assert health["outcome"] == "unavailable"
    assert health["error_class"] == "RuntimeError"
    assert API_KEY not in str(health)


# --------------------------------------------------------------------------- kill switch and opt-out

def test_llm_opt_out_reasons():
    assert llm.llm_opt_out({"llm": {"enabled": True}}) is None
    assert llm.llm_opt_out({}) is None            # missing section: enabled by default
    assert llm.llm_opt_out({"llm": {"enabled": False}}, REPO) == "disabled"
    cfg = {"llm": {"disabled_repos": [REPO]}}
    assert llm.llm_opt_out(cfg, REPO) == "repo-opted-out"
    assert llm.llm_opt_out(cfg, "acme/other") is None


@pytest.mark.parametrize("bad", [
    {"enabled": "yes"},
    {"disabled_repos": "acme/widget"},
    {"disabled_repos": [""]},
    {"max_requests_per_review": 0},
    {"max_requests_per_review": True},
    {"max_tokens_per_review": -1},
    {"max_retries": -1},
    {"max_retries": "2"},
    {"retry_base_delay": 0},
    {"retry_max_delay": -2.0},
])
def test_config_validation_of_reliability_settings(bad):
    with pytest.raises(ValueError):
        config.parse_config_dict({"llm": bad})


def test_valid_reliability_defaults_are_available():
    cfg = config.parse_config_dict({})
    assert cfg["llm"]["enabled"] is True
    assert cfg["llm"]["disabled_repos"] == []
    assert cfg["llm"]["max_retries"] == 2
    assert cfg["llm"]["max_requests_per_review"] == 6


# --------------------------------------------------------------------------- runner: predictable fallback

def _pr(config_yaml):
    gh = FakeGitHub()
    gh.prs[1] = pr_data()
    gh.files[1] = [ChangedFile(
        PATH, "added", 5, 0,
        "@@ -0,0 +1,5 @@\n+import math\n+\n+\n+def mean_size(values):\n"
        "    return sum(values) / len(values)",
    )]
    gh.repo_files[".github/prereview.yml"] = config_yaml
    analysis = {
        "version": analyzer.VERSION,
        "repo": REPO,
        "number": 1,
        "head_sha": gh.prs[1]["head"]["sha"],
        "base_sha": gh.prs[1]["base"]["sha"],
        "base_ref": "main",
        "findings": [{
            "key": "lint-ruff",
            "title": "Unused import",
            "detail": "Remove the unused `math` import on line 1.",
            "severity": "blocking",
        }],
    }
    return gh, analysis


def _inline(gh):
    return [c for review in gh.reviews for c in review["comments"]]


RELIABILITY = "checks:\n  llm_review:\n    only_when_clean: false\n"


def test_kill_switch_skips_the_llm_but_deterministic_checks_still_run(monkeypatch):
    gh, analysis = _pr("llm:\n  enabled: false\n  provider: hermes\n" + RELIABILITY)

    def no_provider(_cfg):
        raise AssertionError("the kill switch must prevent even constructing a provider")

    monkeypatch.setattr(llm, "make_provider", no_provider)
    from prbot.runner import review_pr
    result = review_pr(gh, REPO, 1, analysis=analysis)

    assert result["llm"] == "not-run"
    summary = gh.summary(1)
    assert "disabled by configuration" in summary
    assert "the deterministic checks still ran" in summary
    assert "Unused import" in summary             # the lint finding survived


def test_repo_opt_out_skips_the_llm_but_deterministic_checks_still_run(monkeypatch):
    gh, analysis = _pr(f"llm:\n  provider: hermes\n  disabled_repos:\n    - {REPO}\n" + RELIABILITY)

    def no_provider(_cfg):
        raise AssertionError("an opted-out repository must not construct a provider")

    monkeypatch.setattr(llm, "make_provider", no_provider)
    from prbot.runner import review_pr
    result = review_pr(gh, REPO, 1, analysis=analysis)

    assert result["llm"] == "not-run"
    summary = gh.summary(1)
    assert "opted out for this repository" in summary
    assert "Unused import" in summary


def test_review_output_distinguishes_failed_from_not_run(monkeypatch):
    class DeadProvider:
        budget = None
        last_failure = None

        def complete_json(self, model, system, user, schema, max_tokens):
            return None  # the endpoint stayed silent

    gh, analysis = _pr("llm:\n  provider: hermes\n" + RELIABILITY)
    monkeypatch.setattr(llm, "make_provider", lambda cfg: DeadProvider())
    from prbot.runner import review_pr
    result = review_pr(gh, REPO, 1, analysis=analysis)

    assert result["llm"] == "failed"              # distinct from 'not-run' above
    summary = gh.summary(1)
    assert "model did not return a usable review" in summary
    assert "Unused import" in summary             # provider failure never suppresses checks


def test_review_output_distinguishes_no_findings_from_failed(monkeypatch):
    class QuietProvider:
        budget = None
        last_failure = None

        def complete_json(self, model, system, user, schema, max_tokens):
            if '"change_type"' in system:
                return {"change_type": "feature", "risk": "medium",
                        "description_matches_diff": True, "mismatch_note": ""}
            return {"findings": []}

    gh, analysis = _pr("llm:\n  provider: hermes\n" + RELIABILITY)
    monkeypatch.setattr(llm, "make_provider", lambda cfg: QuietProvider())
    from prbot.runner import review_pr
    result = review_pr(gh, REPO, 1, analysis=analysis)

    assert result["llm"] == "ok"
    summary = gh.summary(1)
    assert "Deep model review found 0 high-confidence issue(s)." in summary
    assert "did not return a usable review" not in summary


def test_exhausted_budget_is_reported_and_cannot_be_exceeded_by_retries(monkeypatch):
    posts = []

    def rate_limited(body):
        posts.append(body)
        raise http_error(429)

    provider = make_provider(post=rate_limited, max_attempts=5)
    gh, analysis = _pr("llm:\n  provider: hermes\n  max_requests_per_review: 1\n" + RELIABILITY)
    monkeypatch.setattr(llm, "make_provider", lambda cfg: provider)
    from prbot.runner import review_pr
    result = review_pr(gh, REPO, 1, analysis=analysis)

    assert result["llm"] == "failed"
    assert len(posts) == 1                        # retries stopped at the budget, not at max_attempts
    assert provider.budget.requests_used == 1
    summary = gh.summary(1)
    assert "request budget of 1 is exhausted" in summary
    assert "deterministic checks still ran" in summary
    assert "Unused import" in summary             # the fallback kept deterministic results intact