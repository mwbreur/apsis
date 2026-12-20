//! OS keyring access. The token never reaches the webview or the frontend.
//!
//! Issue #52: credentials are stored per GitHub host. GitHub.com keeps the
//! historical `github` account (so existing sign-ins keep working unchanged),
//! while every Enterprise Server host gets its own scoped account derived from
//! its validated hostname — a token saved for one host can never be read back
//! while the Console is pointed at another. The active host profile itself is
//! stored alongside them and revalidated on every read.

use serde::{Deserialize, Serialize};

use crate::host::HostProfile;

const SERVICE: &str = "apsis-console";
const LEGACY_SERVICE: &str = "orbit-console";
const GITHUB_ACCOUNT: &str = "github";
const LLM_API_KEY_ACCOUNT: &str = "llm-api-key";
const HOST_PROFILE_ACCOUNT: &str = "host-profile";

pub fn entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, account).map_err(|e| format!("keyring: {e}"))
}

fn read_entry(service: &str, account: &str) -> Result<Option<String>, String> {
    match keyring::Entry::new(service, account).and_then(|entry| entry.get_password()) {
        Ok(token) if !token.is_empty() => Ok(Some(token)),
        Ok(_) => Ok(None),
        Err(keyring::error::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

fn delete_entry(service: &str, account: &str) -> Result<(), String> {
    match keyring::Entry::new(service, account).and_then(|entry| entry.delete_credential()) {
        Ok(()) => Ok(()),
        Err(keyring::error::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

/// Whether a credential is stored for `account` (the current service, plus the
/// legacy Orbit Console service for the historical GitHub.com account).
pub fn has_token(account: &str) -> Result<bool, String> {
    if read_entry(SERVICE, account)?.is_some() {
        return Ok(true);
    }
    if account == GITHUB_ACCOUNT && read_entry(LEGACY_SERVICE, account)?.is_some() {
        return Ok(true);
    }
    Ok(false)
}

/// Read the credential stored for `account`. Only the GitHub.com account falls
/// back to the legacy service; Enterprise Server accounts are strictly scoped.
pub fn read_token(account: &str) -> Result<String, String> {
    if let Some(token) = read_entry(SERVICE, account)? {
        return Ok(token);
    }
    if account == GITHUB_ACCOUNT {
        if let Some(token) = read_entry(LEGACY_SERVICE, account)? {
            return Ok(token);
        }
    }
    Err("not signed in for this GitHub host (no matching entry found in secure storage)".into())
}

/// Store the credential for `account`. For the historical GitHub.com account,
/// also drop the stale Orbit Console copy so the current service wins on an
/// in-place update; a failure there must not lose the freshly saved token.
pub fn save_token(account: &str, token: &str) -> Result<(), String> {
    entry(account)?
        .set_password(token)
        .map_err(|e| format!("keyring: {e}"))?;
    if account == GITHUB_ACCOUNT {
        let _ = delete_entry(LEGACY_SERVICE, account);
    }
    Ok(())
}

/// Remove the credential for `account` only — credentials stored for other
/// GitHub hosts are left untouched.
pub fn clear_token(account: &str) -> Result<(), String> {
    delete_entry(SERVICE, account)?;
    if account == GITHUB_ACCOUNT {
        delete_entry(LEGACY_SERVICE, account)?;
    }
    Ok(())
}

/// Persist the active GitHub host profile (issue #52). The profile is
/// revalidated before writing so an insecure host can never be stored.
pub fn save_host_profile(profile: &HostProfile) -> Result<(), String> {
    profile.validate()?;
    let payload =
        serde_json::to_string(profile).map_err(|e| format!("encode GitHub host profile: {e}"))?;
    entry(HOST_PROFILE_ACCOUNT)?
        .set_password(&payload)
        .map_err(|e| format!("keyring: {e}"))
}

/// Read the stored host profile. `None` means "no profile configured", which
/// callers treat as the GitHub.com default. A corrupt or tampered entry is an
/// error, never a silent fallback to GitHub.com with someone else's token.
pub fn read_host_profile() -> Result<Option<HostProfile>, String> {
    match entry(HOST_PROFILE_ACCOUNT)?.get_password() {
        Ok(value) => {
            let profile: HostProfile = serde_json::from_str(&value).map_err(|e| {
                format!("the stored GitHub host profile is invalid ({e}); set it again in Settings")
            })?;
            profile.validate()?;
            Ok(Some(profile))
        }
        Err(keyring::error::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

pub fn has_llm_api_key() -> Result<bool, String> {
    match entry(LLM_API_KEY_ACCOUNT)?.get_password() {
        Ok(token) => Ok(!token.is_empty()),
        Err(keyring::error::Error::NoEntry) => Ok(false),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

pub fn read_llm_api_key() -> Result<String, String> {
    entry(LLM_API_KEY_ACCOUNT)?
        .get_password()
        .map_err(|e| format!("keyring: {e}"))
}

pub fn save_llm_api_key(token: &str) -> Result<(), String> {
    entry(LLM_API_KEY_ACCOUNT)?
        .set_password(token)
        .map_err(|e| format!("keyring: {e}"))
}

pub fn clear_llm_api_key() -> Result<(), String> {
    match entry(LLM_API_KEY_ACCOUNT)?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::error::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

const GITHUB_APP_SESSION_ACCOUNT: &str = "github-app-session";
const GITHUB_REFRESH_ACCOUNT: &str = "github-refresh";
const GITHUB_APP_CLIENT_ID_ACCOUNT: &str = "github-app-client-id";
const GITHUB_EXPIRY_ACCOUNT: &str = "github-token-expiry";

#[derive(Serialize, Deserialize)]
struct AppSession {
    refresh_token: String,
    client_id: String,
    expires_at: u64,
}

fn encode_app_session(
    refresh_token: &str,
    client_id: &str,
    expires_at: u64,
) -> Result<String, String> {
    serde_json::to_string(&AppSession {
        refresh_token: refresh_token.to_string(),
        client_id: client_id.to_string(),
        expires_at,
    })
    .map_err(|e| format!("encode GitHub App session: {e}"))
}

fn decode_app_session(value: &str) -> Result<(String, String, u64), String> {
    let session: AppSession = serde_json::from_str(value)
        .map_err(|e| format!("invalid stored GitHub App session: {e}"))?;
    if session.refresh_token.is_empty() || session.client_id.is_empty() {
        return Err("invalid stored GitHub App session".to_string());
    }
    Ok((session.refresh_token, session.client_id, session.expires_at))
}

fn delete_account(account: &str) -> Result<(), String> {
    match entry(account)?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::error::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

fn read_legacy_app_session() -> Result<Option<(String, String, u64)>, String> {
    let refresh = match entry(GITHUB_REFRESH_ACCOUNT)?.get_password() {
        Ok(value) => value,
        Err(keyring::error::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(format!("keyring: {e}")),
    };
    let client_id = match entry(GITHUB_APP_CLIENT_ID_ACCOUNT)?.get_password() {
        Ok(value) => value,
        Err(keyring::error::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(format!("keyring: {e}")),
    };
    let expiry = match entry(GITHUB_EXPIRY_ACCOUNT)?.get_password() {
        Ok(value) => value,
        Err(keyring::error::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(format!("keyring: {e}")),
    };
    let expiry = expiry
        .parse::<u64>()
        .map_err(|_| "invalid stored GitHub token expiry".to_string())?;
    Ok(Some((refresh, client_id, expiry)))
}

pub fn save_app_session(
    refresh_token: &str,
    client_id: &str,
    expires_at: u64,
) -> Result<(), String> {
    // One keyring entry makes the refresh token, client ID and expiry atomic:
    // a failed write cannot leave a half-written session behind.
    let payload = encode_app_session(refresh_token, client_id, expires_at)?;
    entry(GITHUB_APP_SESSION_ACCOUNT)?
        .set_password(&payload)
        .map_err(|e| format!("keyring: {e}"))?;
    // Migrate away from the older three-entry layout. A failure here is not
    // fatal: the new entry is authoritative and is read first.
    let _ = delete_account(GITHUB_REFRESH_ACCOUNT);
    let _ = delete_account(GITHUB_APP_CLIENT_ID_ACCOUNT);
    let _ = delete_account(GITHUB_EXPIRY_ACCOUNT);
    Ok(())
}

pub fn read_app_session() -> Result<Option<(String, String, u64)>, String> {
    match entry(GITHUB_APP_SESSION_ACCOUNT)?.get_password() {
        Ok(value) => decode_app_session(&value).map(Some),
        Err(keyring::error::Error::NoEntry) => read_legacy_app_session(),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

pub fn clear_app_session() -> Result<(), String> {
    let mut first_error = None;
    for account in [
        GITHUB_APP_SESSION_ACCOUNT,
        GITHUB_REFRESH_ACCOUNT,
        GITHUB_APP_CLIENT_ID_ACCOUNT,
        GITHUB_EXPIRY_ACCOUNT,
    ] {
        if let Err(e) = delete_account(account) {
            first_error.get_or_insert(e);
        }
    }
    match first_error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{decode_app_session, encode_app_session};

    #[test]
    fn app_session_roundtrips_through_one_serialized_entry() {
        let encoded = encode_app_session("refresh-token", "client-id", 1_900_000_000).unwrap();
        assert!(encoded.starts_with('{'));
        assert_eq!(
            decode_app_session(&encoded).unwrap(),
            (
                "refresh-token".to_string(),
                "client-id".to_string(),
                1_900_000_000
            )
        );
    }

    #[test]
    fn rejects_malformed_app_session_payloads() {
        assert!(decode_app_session("not json").is_err());
        assert!(decode_app_session("{}").is_err());
        assert!(
            decode_app_session(r#"{"refresh_token":"","client_id":"c","expires_at":1}"#).is_err()
        );
        assert!(
            decode_app_session(r#"{"refresh_token":"r","client_id":"","expires_at":1}"#).is_err()
        );
    }
}
