"""Regression tests for #57: HTTPS-only credential transport, redirect refusal, startup validation."""
import email.message

import pytest
import urllib.request as ur

from prbot.github import ConfigurationError, GitHub, _StripAuthOnRedirect

from .test_hardening import _CapturingOpener


# ------------------------------------------------------------- startup validation

def test_plaintext_api_url_is_rejected_at_startup():
    with pytest.raises(ConfigurationError):
        GitHub(token="***", api_url="http://api.example.com")


def test_graphql_env_override_must_also_be_secure(monkeypatch):
    monkeypatch.setenv("GITHUB_GRAPHQL_URL", "http://ghe.lan/graphql")
    with pytest.raises(ConfigurationError):
        GitHub(api_url="https://api.github.com")


def test_loopback_is_the_documented_test_mode_exception():
    gh = GitHub(token="***", api_url="http://localhost:8080")
    assert gh.api == "http://localhost:8080"


# ------------------------------------------------------------- credential attach rules

def test_plaintext_same_host_never_receives_token(monkeypatch):
    opener = _CapturingOpener()
    monkeypatch.setattr("prbot.github._OPENER", opener)
    gh = GitHub(token="***")
    # Same netloc as the API but downgraded to http: origin differs -> no credentials.
    gh.request("GET", "http://api.github.com/user", read=True)
    assert opener.requests[-1].get_header("Authorization") is None


def test_loopback_test_mode_attaches_token(monkeypatch):
    opener = _CapturingOpener()
    monkeypatch.setattr("prbot.github._OPENER", opener)
    gh = GitHub(token="***", api_url="http://localhost:8080")
    gh.request("GET", "http://localhost:8080/user", read=True)
    assert opener.requests[-1].get_header("Authorization") == "Bearer ***"


# ------------------------------------------------------------- redirect handling

def _redirect(newurl, authed=True):
    req = ur.Request("https://api.github.com/repos/x/pulls/1",
                     headers={"Authorization": "***"} if authed else {})
    handler = _StripAuthOnRedirect()
    return handler.redirect_request(req, None, 302, "Found", email.message.Message(), newurl)


def test_authed_downgrade_to_http_is_refused_before_the_hop():
    # Returning None makes urllib raise HTTPError instead of following to plaintext.
    assert _redirect("http://api.github.com/repos/x/pulls/2") is None


def test_authed_redirect_to_plain_host_is_refused():
    assert _redirect("http://evil.example/blob") is None


def test_authed_cross_host_https_redirect_follows_with_token_stripped():
    new = _redirect("https://objects.githubusercontent.com/blob")
    assert new is not None
    assert new.get_header("Authorization") is None


def test_authed_port_change_strips_the_token():
    new = _redirect("https://api.github.com:8443/repos/x/pulls/2")
    assert new is not None
    assert new.get_header("Authorization") is None


def test_same_origin_https_redirect_keeps_the_token():
    new = _redirect("https://api.github.com/repos/x/pulls/2")
    assert new is not None
    assert new.get_header("Authorization") == "***"


def test_unauthenticated_http_redirect_still_follows_without_credentials():
    new = _redirect("http://example.com/blob", authed=False)
    assert new is not None
    assert new.get_header("Authorization") is None


def test_authed_redirect_to_loopback_http_is_allowed_and_stripped_on_origin_change():
    new = _redirect("http://localhost:9000/blob")
    assert new is not None
    assert new.get_header("Authorization") is None

def test_server_url_env_is_validated_fail_closed(monkeypatch):
    """Issue #57: GITHUB_SERVER_URL feeds clone/fetch URLs; plaintext or hostile
    values must raise instead of sending the token down an insecure path."""
    from prbot.github import ConfigurationError
    from prbot.workspace import server_url

    monkeypatch.setenv("GITHUB_SERVER_URL", "http://github.example.com")
    with pytest.raises(ConfigurationError):
        server_url()

    monkeypatch.setenv("GITHUB_SERVER_URL", "http://127.0.0.1:8080")
    assert server_url() == "http://127.0.0.1:8080"  # documented loopback test mode

    monkeypatch.delenv("GITHUB_SERVER_URL")
    assert server_url() == "https://github.com"
