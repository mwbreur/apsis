//! OS keyring access. The token never reaches the webview or the frontend.

const SERVICE: &str = "apsis-console";
const GITHUB_ACCOUNT: &str = "github";
const LLM_API_KEY_ACCOUNT: &str = "llm-api-key";

pub fn entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, account).map_err(|e| format!("keyring: {e}"))
}

pub fn has_token() -> Result<bool, String> {
    match entry(GITHUB_ACCOUNT)?.get_password() {
        Ok(token) => Ok(!token.is_empty()),
        Err(keyring::error::Error::NoEntry) => Ok(false),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

pub fn read_token() -> Result<String, String> {
    entry(GITHUB_ACCOUNT)?
        .get_password()
        .map_err(|e| format!("keyring: {e}"))
}

pub fn save_token(token: &str) -> Result<(), String> {
    entry(GITHUB_ACCOUNT)?
        .set_password(token)
        .map_err(|e| format!("keyring: {e}"))
}

pub fn clear_token() -> Result<(), String> {
    match entry(GITHUB_ACCOUNT)?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::error::Error::NoEntry) => Ok(()),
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
