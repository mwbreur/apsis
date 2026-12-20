//! GitHub host profiles (issue #52).
//!
//! The Console talks to exactly one GitHub host: GitHub.com by default, or an
//! explicitly configured GitHub Enterprise Server instance. Endpoints are always
//! *derived* from the validated host — REST and GraphQL URLs are never accepted
//! as free-form configuration, so a token can only ever be sent to the API of
//! the host it was stored for.
//!
//! The validation rules mirror the Python engine's host handling in
//! `prbot/github.py` / `prbot/cli.py`: HTTPS only (plaintext http is tolerated
//! solely for loopback test hosts), no credentials or paths in the configured
//! URL, and GitHub-operated hosts are never accepted as Enterprise Server
//! instances. Anything invalid fails closed with a message that says what to do.

use serde::{Deserialize, Serialize};

/// The default host. Behavior against GitHub.com is unchanged by this feature.
pub const GITHUB_COM_HOST: &str = "github.com";

const GITHUB_REST_BASE: &str = "https://api.github.com";
const GITHUB_GRAPHQL_URL: &str = "https://api.github.com/graphql";

/// Which kind of GitHub deployment a profile points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    /// github.com — the public service and its fixed API endpoints.
    Github,
    /// A customer-hosted GitHub Enterprise Server instance.
    Enterprise,
}

/// A validated GitHub host: everything the client needs to derive endpoints
/// and scope stored credentials. Serializes to the keyring as
/// `{"kind": "...", "hostname": "...", "scheme": "..."}`; [`HostProfile::validate`]
/// re-checks every field when a stored profile is read back, so a tampered or
/// corrupt entry fails closed instead of being trusted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostProfile {
    pub kind: HostKind,
    /// Normalized hostname, lowercased, with a non-default port when given.
    pub hostname: String,
    /// URL scheme this host is served under ("https", or "http" for loopback).
    pub scheme: String,
}

impl Default for HostProfile {
    fn default() -> Self {
        Self::github()
    }
}

impl HostProfile {
    /// The GitHub.com profile with the fixed public API endpoints.
    pub fn github() -> Self {
        Self {
            kind: HostKind::Github,
            hostname: GITHUB_COM_HOST.to_string(),
            scheme: "https".to_string(),
        }
    }

    /// Validate and normalize user input into a profile.
    ///
    /// Empty input (or `github.com` / `www.github.com`) selects the default
    /// GitHub.com profile. Anything else must be a full Enterprise Server root
    /// URL; every rejection explains what was wrong and how to fix it.
    pub fn parse(input: &str) -> Result<Self, String> {
        let trimmed = input.trim();
        if trimmed.is_empty() || is_github_com(trimmed) {
            return Ok(Self::github());
        }

        if !trimmed.contains("://") {
            return Err(format!(
                "'{trimmed}' is not a valid GitHub host. Enter the full Enterprise Server \
                 URL including the scheme (for example https://ghe.example.com), or leave it \
                 as GitHub.com."
            ));
        }

        let url = reqwest::Url::parse(trimmed).map_err(|_| {
            format!(
                "'{trimmed}' is not a valid URL. Enter your GitHub Enterprise Server root \
                 URL, for example https://ghe.example.com."
            )
        })?;

        // HTTPS only; plaintext http is tolerated solely for loopback test hosts
        // (mirrors prbot/github.py's _scheme_ok).
        let scheme = url.scheme();
        if scheme != "https" && !(scheme == "http" && is_loopback_host(url.host_str())) {
            return Err(format!(
                "The GitHub host must be an https URL (got '{trimmed}'); plaintext http is \
                 only allowed for loopback test hosts such as http://localhost."
            ));
        }

        let hostname = url.host_str().ok_or_else(|| {
            format!(
                "'{trimmed}' does not contain a hostname. Enter your Enterprise Server root URL."
            )
        })?;

        if url.username() != "" || url.password().is_some() {
            return Err(
                "The GitHub host URL must not contain a username or password. Tokens are stored \
                 separately in the OS keyring and never embedded in URLs."
                    .into(),
            );
        }

        let path = url.path();
        if !path.is_empty() && path != "/" {
            return Err(format!(
                "Enter the Enterprise Server root URL without a path (got '{trimmed}'). The REST \
                 and GraphQL endpoints are derived from the host automatically — do not point the \
                 Console at /api/v3 or another sub-path."
            ));
        }

        if trimmed.contains('?') || trimmed.contains('#') {
            return Err(
                "The GitHub host URL must not contain a query or fragment. Enter only the server \
                 root URL, for example https://ghe.example.com."
                    .into(),
            );
        }

        validate_hostname(hostname, trimmed)?;

        let normalized = normalize_host(&url);
        Ok(Self {
            kind: HostKind::Enterprise,
            hostname: normalized,
            scheme: scheme.to_string(),
        })
    }

    /// Re-check a profile that came from storage (or anywhere else) so an
    /// invalid entry can never be used to build endpoints or pick credentials.
    pub fn validate(&self) -> Result<(), String> {
        match self.kind {
            HostKind::Github => {
                if self.hostname != GITHUB_COM_HOST || self.scheme != "https" {
                    return Err(
                        "the stored GitHub.com host profile is inconsistent; reset it to GitHub.com in Settings."
                            .into(),
                    );
                }
            }
            HostKind::Enterprise => {
                validate_hostname(&self.hostname, &self.hostname)?;
                if self.hostname.ends_with(".github.com") || self.hostname == "api.github.com" {
                    return Err(format!(
                        "'{}' is a GitHub-operated host, not an Enterprise Server instance; \
                         use GitHub.com or your server's own hostname.",
                        self.hostname
                    ));
                }
                if self.scheme != "https"
                    && !(self.scheme == "http" && is_loopback_hostname(&self.hostname))
                {
                    return Err(format!(
                        "the stored GitHub host '{}' uses the insecure scheme '{}'; only https \
                         (or loopback http for local testing) is allowed.",
                        self.hostname, self.scheme
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn is_github(&self) -> bool {
        self.kind == HostKind::Github
    }

    /// REST API base URL, derived from the validated host only.
    pub fn rest_base(&self) -> String {
        match self.kind {
            HostKind::Github => GITHUB_REST_BASE.to_string(),
            // GitHub Enterprise Server serves the REST API under /api/v3.
            HostKind::Enterprise => format!("{}/api/v3", self.base_url()),
        }
    }

    /// GraphQL endpoint, derived from the validated host only.
    pub fn graphql_url(&self) -> String {
        match self.kind {
            HostKind::Github => GITHUB_GRAPHQL_URL.to_string(),
            // GHE serves GraphQL at the server root /graphql (prbot/github.py:
            // graphql_url strips the /v3 suffix of the REST base and appends it).
            HostKind::Enterprise => format!("{}/graphql", self.base_url()),
        }
    }

    /// `{scheme}://{hostname}` with no trailing slash.
    pub fn base_url(&self) -> String {
        format!("{}://{}", self.scheme, self.hostname)
    }

    /// Human-readable host name for the settings UI.
    pub fn label(&self) -> String {
        match self.kind {
            HostKind::Github => "GitHub.com".to_string(),
            HostKind::Enterprise => self.hostname.clone(),
        }
    }

    /// Keyring account this profile's credential is stored under. GitHub.com
    /// keeps the historical `github` account so existing sign-ins are unaffected;
    /// every Enterprise Server host gets its own scoped account, so a token can
    /// never be read back while pointed at a different host.
    pub fn credential_account(&self) -> String {
        match self.kind {
            HostKind::Github => "github".to_string(),
            HostKind::Enterprise => format!("ghe::{}", self.hostname),
        }
    }
}

fn is_github_com(input: &str) -> bool {
    let lowered = input.to_ascii_lowercase();
    matches!(
        lowered.trim_end_matches('/'),
        "github.com"
            | "www.github.com"
            | "https://github.com"
            | "http://github.com"
            | "https://www.github.com"
            | "http://www.github.com"
    )
}

fn is_loopback_host(host: Option<&str>) -> bool {
    host.map(is_loopback_hostname).unwrap_or(false)
}

/// `localhost`, `<anything>.localhost` or a loopback IP literal — the same set
/// prbot/github.py accepts for plaintext test mode.
fn is_loopback_hostname(host: &str) -> bool {
    let lowered = host.to_ascii_lowercase();
    if lowered == "localhost" || lowered.ends_with(".localhost") {
        return true;
    }
    lowered
        .parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// Fail closed on hostnames that could smuggle something into a URL, a display
/// label or a keyring account name.
fn validate_hostname(hostname: &str, original: &str) -> Result<(), String> {
    if hostname.is_empty() || hostname.ends_with('.') || hostname.contains("..") {
        return Err(format!(
            "'{original}' does not contain a valid hostname. Enter your Enterprise Server root \
             URL, for example https://ghe.example.com."
        ));
    }
    if !hostname
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return Err(format!(
            "'{original}' contains characters that are not allowed in a GitHub host. Use a \
             plain hostname such as https://ghe.example.com."
        ));
    }
    if hostname.eq_ignore_ascii_case("api.github.com") {
        return Err(
            "api.github.com is GitHub.com's own REST endpoint, not an Enterprise Server host. \
             The Console derives API endpoints from the host you configure — leave the host as \
             GitHub.com for github.com."
                .into(),
        );
    }
    if hostname.ends_with(".github.com") {
        return Err(format!(
            "'{hostname}' is operated by GitHub, not a customer-hosted Enterprise Server. Use \
             GitHub.com (the default) or your instance's own hostname."
        ));
    }
    Ok(())
}

/// Lowercase the host and keep only a non-default port, so `https://h:443` and
/// `https://h` normalize to the same credential account.
fn normalize_host(url: &reqwest::Url) -> String {
    let hostname = url.host_str().unwrap_or("").to_ascii_lowercase();
    // NB: `port_or_known_default()` returns the explicit port when one is set,
    // so it can never distinguish `h:8443` from itself — compare against the
    // scheme's static default instead (only https/http reach this function).
    let known_default = match url.scheme() {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    };
    match url.port() {
        // An explicit port that equals the scheme default adds nothing; drop it
        // so `https://h:443` and `https://h` scope to one credential account.
        Some(port) if Some(port) != known_default => format!("{hostname}:{port}"),
        _ => hostname,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_github_com_inputs_select_the_default_profile() {
        for input in [
            "",
            "   ",
            "github.com",
            "GitHub.COM",
            "https://github.com",
            "www.github.com",
        ] {
            let profile = HostProfile::parse(input).unwrap();
            assert!(profile.is_github());
            assert_eq!(profile.rest_base(), "https://api.github.com");
            assert_eq!(profile.graphql_url(), "https://api.github.com/graphql");
            assert_eq!(profile.credential_account(), "github");
            assert_eq!(profile.label(), "GitHub.com");
        }
    }

    #[test]
    fn enterprise_endpoints_are_derived_from_the_validated_host() {
        let profile = HostProfile::parse("https://ghe.example.com").unwrap();
        assert!(!profile.is_github());
        assert_eq!(profile.hostname, "ghe.example.com");
        assert_eq!(profile.rest_base(), "https://ghe.example.com/api/v3");
        assert_eq!(profile.graphql_url(), "https://ghe.example.com/graphql");
        assert_eq!(profile.label(), "ghe.example.com");
    }

    #[test]
    fn hosts_are_normalized_for_stable_credential_scoping() {
        let plain = HostProfile::parse("https://GHE.Example.COM").unwrap();
        let with_default_port = HostProfile::parse("https://ghe.example.com:443").unwrap();
        assert_eq!(plain, with_default_port);

        let with_port = HostProfile::parse("https://ghe.example.com:8443").unwrap();
        assert_eq!(with_port.hostname, "ghe.example.com:8443");
        assert_eq!(with_port.rest_base(), "https://ghe.example.com:8443/api/v3");
        // The same host always maps to the same keyring account, and different
        // hosts never share one.
        assert_eq!(plain.credential_account(), "ghe::ghe.example.com");
        assert_ne!(plain.credential_account(), with_port.credential_account());
        assert_ne!(plain.credential_account(), "github");
    }

    #[test]
    fn insecure_schemes_fail_closed_except_for_loopback() {
        let err = HostProfile::parse("http://ghe.example.com").unwrap_err();
        assert!(
            err.contains("https"),
            "message must explain the https requirement: {err}"
        );

        for local in [
            "http://localhost:8443",
            "http://127.0.0.1:9000",
            "http://apsis.localhost",
        ] {
            let profile = HostProfile::parse(local).unwrap();
            assert_eq!(profile.scheme, "http");
        }

        let ws = HostProfile::parse("ws://ghe.example.com");
        assert!(ws.is_err());
    }

    #[test]
    fn missing_scheme_and_garbage_inputs_fail_closed_with_guidance() {
        let err = HostProfile::parse("ghe.example.com").unwrap_err();
        assert!(
            err.contains("https://"),
            "message must show the expected form: {err}"
        );
        assert!(HostProfile::parse("not a url at all").is_err());
        assert!(HostProfile::parse("https://").is_err());
    }

    #[test]
    fn urls_with_credentials_paths_or_queries_are_refused() {
        let userinfo = HostProfile::parse("https://user:***@ghe.example.com").unwrap_err();
        assert!(userinfo.to_lowercase().contains("password"), "{userinfo}");

        let path = HostProfile::parse("https://ghe.example.com/api/v3").unwrap_err();
        assert!(
            path.contains("root URL"),
            "message must say root URL: {path}"
        );

        let query = HostProfile::parse("https://ghe.example.com/?x=1").unwrap_err();
        assert!(!query.is_empty());
    }

    #[test]
    fn github_operated_hosts_are_never_accepted_as_enterprise() {
        let api = HostProfile::parse("https://api.github.com").unwrap_err();
        assert!(api.contains("GitHub.com"), "{api}");
        let sub = HostProfile::parse("https://gist.github.com").unwrap_err();
        assert!(sub.to_lowercase().contains("github"), "{sub}");
    }

    #[test]
    fn stored_profiles_are_revalidated_on_read() {
        let tampered = HostProfile {
            kind: HostKind::Enterprise,
            hostname: "evil.example".into(),
            scheme: "ftp".into(),
        };
        assert!(tampered.validate().is_err());

        let plaintext_remote = HostProfile {
            kind: HostKind::Enterprise,
            hostname: "ghe.example.com".into(),
            scheme: "http".into(),
        };
        assert!(plaintext_remote.validate().is_err());

        let ok = HostProfile::parse("https://ghe.example.com").unwrap();
        assert!(ok.validate().is_ok());
        assert!(HostProfile::github().validate().is_ok());
    }

    #[test]
    fn profiles_round_trip_through_storage_format() {
        let profile = HostProfile::parse("https://ghe.example.com:8443").unwrap();
        let json = serde_json::to_string(&profile).unwrap();
        let restored: HostProfile = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, profile);
        restored.validate().unwrap();
    }
}
