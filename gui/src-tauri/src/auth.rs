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
