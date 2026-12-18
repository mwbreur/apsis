//! OS keyring access. The token never reaches the webview or the frontend.

const SERVICE: &str = "apsis-console";
const LEGACY_SERVICE: &str = "orbit-console";
const GITHUB_ACCOUNT: &str = "github";
const LLM_API_KEY_ACCOUNT: &str = "llm-api-key";

pub fn entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, account).map_err(|e| format!("keyring: {e}"))
}

fn read_entry(service: &str) -> Result<Option<String>, String> {
    match keyring::Entry::new(service, GITHUB_ACCOUNT).and_then(|entry| entry.get_password()) {
        Ok(token) if !token.is_empty() => Ok(Some(token)),
        Ok(_) => Ok(None),
        Err(keyring::error::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

fn delete_entry(service: &str) -> Result<(), String> {
    match keyring::Entry::new(service, GITHUB_ACCOUNT).and_then(|entry| entry.delete_credential()) {
        Ok(()) => Ok(()),
        Err(keyring::error::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

pub fn has_token() -> Result<bool, String> {
    Ok(read_entry(SERVICE)?.is_some() || read_entry(LEGACY_SERVICE)?.is_some())
}

pub fn read_token() -> Result<String, String> {
    if let Some(token) = read_entry(SERVICE)? {
        return Ok(token);
    }
    read_entry(LEGACY_SERVICE)?
        .ok_or_else(|| "not signed in (no matching entry found in secure storage)".to_string())
}

pub fn save_token(token: &str) -> Result<(), String> {
    entry(GITHUB_ACCOUNT)?
        .set_password(token)
        .map_err(|e| format!("keyring: {e}"))?;
    // The app was previously named Orbit Console. Drop that stale copy so the
    // current service wins if a user updates in place. A failure here must not
    // lose the freshly saved current token.
    let _ = delete_entry(LEGACY_SERVICE);
    Ok(())
}

pub fn clear_token() -> Result<(), String> {
    delete_entry(SERVICE)?;
    delete_entry(LEGACY_SERVICE)?;
    Ok(())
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

const GITHUB_REFRESH_ACCOUNT: &str = "github-refresh";
const GITHUB_APP_CLIENT_ID_ACCOUNT: &str = "github-app-client-id";
const GITHUB_EXPIRY_ACCOUNT: &str = "github-token-expiry";

pub fn save_app_session(
    refresh_token: &str,
    client_id: &str,
    expires_at: u64,
) -> Result<(), String> {
    entry(GITHUB_REFRESH_ACCOUNT)?
        .set_password(refresh_token)
        .map_err(|e| format!("keyring: {e}"))?;
    entry(GITHUB_APP_CLIENT_ID_ACCOUNT)?
        .set_password(client_id)
        .map_err(|e| format!("keyring: {e}"))?;
    entry(GITHUB_EXPIRY_ACCOUNT)?
        .set_password(&expires_at.to_string())
        .map_err(|e| format!("keyring: {e}"))?;
    Ok(())
}

pub fn read_app_session() -> Result<Option<(String, String, u64)>, String> {
    let refresh = match entry(GITHUB_REFRESH_ACCOUNT)?.get_password() {
        Ok(value) => value,
        Err(keyring::error::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(format!("keyring: {e}")),
    };
    let client_id = entry(GITHUB_APP_CLIENT_ID_ACCOUNT)?
        .get_password()
        .map_err(|e| format!("keyring: {e}"))?;
    let expiry = entry(GITHUB_EXPIRY_ACCOUNT)?
        .get_password()
        .map_err(|e| format!("keyring: {e}"))?
        .parse::<u64>()
        .map_err(|_| "invalid stored GitHub token expiry".to_string())?;
    Ok(Some((refresh, client_id, expiry)))
}

pub fn clear_app_session() -> Result<(), String> {
    for account in [
        GITHUB_REFRESH_ACCOUNT,
        GITHUB_APP_CLIENT_ID_ACCOUNT,
        GITHUB_EXPIRY_ACCOUNT,
    ] {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::error::Error::NoEntry) => {}
            Err(e) => return Err(format!("keyring: {e}")),
        }
    }
    Ok(())
}
