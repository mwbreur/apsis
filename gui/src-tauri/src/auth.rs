//! OS keyring access. The token never reaches the webview or the frontend.

const SERVICE: &str = "orbit-console";
const ACCOUNT: &str = "github";

pub fn entry() -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| format!("keyring: {e}"))
}

pub fn has_token() -> Result<bool, String> {
    match entry()?.get_password() {
        Ok(token) => Ok(!token.is_empty()),
        Err(keyring::error::Error::NoEntry) => Ok(false),
        Err(e) => Err(format!("keyring: {e}")),
    }
}

pub fn read_token() -> Result<String, String> {
    entry()?.get_password().map_err(|e| format!("keyring: {e}"))
}

pub fn save_token(token: &str) -> Result<(), String> {
    entry()?
        .set_password(token)
        .map_err(|e| format!("keyring: {e}"))
}

pub fn clear_token() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) => Ok(()),
        Err(keyring::error::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("keyring: {e}")),
    }
}
