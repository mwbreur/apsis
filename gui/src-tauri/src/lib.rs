//! Apsis Console: a read-only Tauri front end over the GitHub API.
//!
//! The engine (Apsis/prbot) stays the only writer. This app reads repository and PR
//! metadata plus check runs, and never posts comments, labels, statuses, or commits.

pub mod auth;
pub mod engine;
pub mod github;

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::State;

use github::{AccountDto, Api, PrDetailDto, PrDto, RepoDto};

#[derive(Clone)]
struct PendingDeviceAuth {
    client_id: String,
    device_code: String,
    expires_at: u64,
    interval: u64,
}

pub struct AppState {
    token: Mutex<Option<String>>,
    pending_device: Mutex<Option<PendingDeviceAuth>>,
    refresh_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    fn new() -> Self {
        Self {
            token: Mutex::new(None),
            pending_device: Mutex::new(None),
            refresh_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn set_token(&self, token: Option<String>) {
        if let Ok(mut guard) = self.token.lock() {
            *guard = token;
        }
    }

    fn token(&self) -> Option<String> {
        self.token.lock().ok().and_then(|token| token.clone())
    }
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn stored_token(state: &AppState) -> Result<Option<String>, String> {
    if let Some(token) = state.token() {
        return Ok(Some(token));
    }
    match auth::read_token() {
        Ok(token) => Ok(Some(token)),
        // Do not turn a keyring failure into "signed out"; the caller needs
        // to distinguish a storage problem from a missing credential.
        Err(err) => Err(format!("could not read saved GitHub token: {err}")),
    }
}

async fn refresh_access_token(
    state: &AppState,
    refresh_token: String,
    client_id: String,
) -> Result<Option<String>, String> {
    let response = reqwest::Client::new()
        .post("https://github.com/login/oauth/access_token")
        .header("Accept", "application/json")
        .form(&[
            ("client_id", client_id.as_str()),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("GitHub token refresh failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub token refresh failed: {e}"))?
        .json::<OAuthTokenResponse>()
        .await
        .map_err(|e| format!("GitHub token refresh response was invalid: {e}"))?;

    if let Some(error) = response.error {
        return Err(response.error_description.unwrap_or(error));
    }
    let access = response
        .access_token
        .ok_or_else(|| "GitHub did not return a refreshed access token".to_string())?;
    let next_refresh = response.refresh_token.unwrap_or(refresh_token);
    let expiry = unix_now().saturating_add(response.expires_in.unwrap_or(28_800));
    auth::save_token(&access)?;
    auth::save_app_session(&next_refresh, &client_id, expiry)?;
    state.set_token(Some(access.clone()));
    Ok(Some(access))
}

async fn token_from_state(state: &AppState) -> Result<Option<String>, String> {
    let token = stored_token(state)?;
    let Some(token) = token else {
        return Ok(None);
    };
    let needs_refresh = match auth::read_app_session()? {
        Some((_, _, expires_at)) => expires_at <= unix_now().saturating_add(60),
        None => return Ok(Some(token)),
    };
    if !needs_refresh {
        return Ok(Some(token));
    }

    // Refresh tokens rotate, so serialize refreshes and re-read after locking.
    // A second waiter then sees the freshly saved token and returns it without
    // consuming the same refresh token twice.
    let _refresh_guard = state.refresh_lock.lock().await;
    let token = stored_token(state)?;
    let Some(token) = token else {
        return Ok(None);
    };
    let Some((refresh, client_id, expires_at)) = auth::read_app_session()? else {
        return Ok(Some(token));
    };
    if expires_at > unix_now().saturating_add(60) {
        return Ok(Some(token));
    }
    refresh_access_token(state, refresh, client_id).await
}

async fn api_from_state(state: &AppState) -> Result<Api, String> {
    token_from_state(state)
        .await?
        .map(Api::from_token)
        .ok_or_else(|| "not signed in (no matching entry found in secure storage)".to_string())
}

fn is_verification_server_error(error: &str) -> bool {
    error.starts_with("GitHub API 5") || error.to_lowercase().contains("network error")
}

#[derive(Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Serialize)]
struct DeviceAuthStartDto {
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    interval: u64,
}

#[derive(Serialize)]
struct DeviceAuthPollDto {
    complete: bool,
    interval: u64,
    account: Option<AccountDto>,
}

fn device_error_is_terminal(error: &str) -> bool {
    matches!(
        error,
        "access_denied"
            | "expired_token"
            | "invalid_grant"
            | "bad_device_code"
            | "bad_verification_code"
    )
}

#[tauri::command]
async fn start_github_app_login(
    state: State<'_, AppState>,
    client_id: String,
) -> Result<DeviceAuthStartDto, String> {
    let client_id = client_id.trim().to_string();
    if client_id.is_empty() || client_id.len() > 256 {
        return Err("Enter a valid GitHub App client ID.".into());
    }
    let response = reqwest::Client::new()
        .post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .form(&[
            ("client_id", client_id.as_str()),
            ("scope", "offline_access"),
        ])
        .send()
        .await
        .map_err(|e| format!("Could not start GitHub authorization: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Could not start GitHub authorization: {e}"))?
        .json::<DeviceCodeResponse>()
        .await
        .map_err(|e| format!("GitHub device authorization response was invalid: {e}"))?;
    let interval = response.interval.unwrap_or(5).max(5);
    let expires_at = unix_now().saturating_add(response.expires_in);
    *state
        .pending_device
        .lock()
        .map_err(|_| "device login state unavailable".to_string())? = Some(PendingDeviceAuth {
        client_id,
        device_code: response.device_code,
        expires_at,
        interval,
    });
    Ok(DeviceAuthStartDto {
        user_code: response.user_code,
        verification_uri: response.verification_uri,
        expires_in: response.expires_in,
        interval,
    })
}

#[tauri::command]
async fn poll_github_app_login(state: State<'_, AppState>) -> Result<DeviceAuthPollDto, String> {
    let pending = state
        .pending_device
        .lock()
        .map_err(|_| "device login state unavailable".to_string())?
        .clone()
        .ok_or_else(|| "No GitHub App login is pending.".to_string())?;
    if unix_now() >= pending.expires_at {
        *state
            .pending_device
            .lock()
            .map_err(|_| "device login state unavailable".to_string())? = None;
        return Err("GitHub device code expired. Start the login again.".into());
    }

    let response = reqwest::Client::new()
        .post("https://github.com/login/oauth/access_token")
        .header("Accept", "application/json")
        .form(&[
            ("client_id", pending.client_id.as_str()),
            ("device_code", pending.device_code.as_str()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .send()
        .await
        .map_err(|e| format!("GitHub authorization poll failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("GitHub authorization poll failed: {e}"))?
        .json::<OAuthTokenResponse>()
        .await
        .map_err(|e| format!("GitHub authorization response was invalid: {e}"))?;

    if let Some(error) = response.error {
        if error == "authorization_pending" {
            return Ok(DeviceAuthPollDto {
                complete: false,
                interval: pending.interval,
                account: None,
            });
        }
        if error == "slow_down" {
            let interval = pending.interval.saturating_add(5);
            if let Ok(mut guard) = state.pending_device.lock() {
                if let Some(current) = guard.as_mut() {
                    current.interval = interval;
                }
            }
            return Ok(DeviceAuthPollDto {
                complete: false,
                interval,
                account: None,
            });
        }
        if device_error_is_terminal(&error) {
            *state
                .pending_device
                .lock()
                .map_err(|_| "device login state unavailable".to_string())? = None;
            return Err(match error.as_str() {
                "access_denied" => "GitHub authorization was denied.".to_string(),
                "expired_token" => "GitHub device code expired. Start the login again.".to_string(),
                _ => "GitHub authorization ended. Start the login again.".to_string(),
            });
        }
        // Transient failures (for example a server error or bad response)
        // keep the pending device code so the UI can retry with backoff.
        return Err(response.error_description.unwrap_or(error));
    }

    let access = response
        .access_token
        .ok_or_else(|| "GitHub did not return an access token.".to_string())?;
    let refresh = response.refresh_token.ok_or_else(|| {
        "GitHub did not return a refresh token; ensure offline_access is enabled.".to_string()
    })?;
    let expires_at = unix_now().saturating_add(response.expires_in.unwrap_or(28_800));
    auth::save_token(&access)?;
    auth::save_app_session(&refresh, &pending.client_id, expires_at)?;
    state.set_token(Some(access.clone()));
    *state
        .pending_device
        .lock()
        .map_err(|_| "device login state unavailable".to_string())? = None;

    match Api::from_token(access).whoami().await {
        Ok(account) => Ok(DeviceAuthPollDto {
            complete: true,
            interval: pending.interval,
            account: Some(account),
        }),
        Err(err) => {
            let _ = auth::clear_token();
            let _ = auth::clear_app_session();
            state.set_token(None);
            Err(err)
        }
    }
}

#[tauri::command]
async fn save_token(state: State<'_, AppState>, token: String) -> Result<AccountDto, String> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("Paste a GitHub personal access token.".into());
    }

    // Clear the App session before replacing the PAT. If this fails, abort
    // without changing the credential so the old authentication stays intact.
    auth::clear_app_session()?;
    github::save_token(&token)?;
    // Keep the token in memory for this session as well as the keyring, so the
    // first repository load does not depend on a second keyring read.
    state.set_token(Some(token.clone()));
    match Api::from_token(token.clone()).whoami().await {
        Ok(account) => Ok(account),
        Err(err) => {
            if is_verification_server_error(&err) {
                // A 5xx or network failure is not evidence that the token is
                // bad. Keep it so the next start can retry instead of forcing
                // the user to paste it again.
                return Err(format!("{err} Your token was saved; retry."));
            }
            // Don't leave an unusable token in the keychain or memory.
            let _ = github::clear_token();
            state.set_token(None);
            Err(err)
        }
    }
}

#[tauri::command]
async fn whoami(state: State<'_, AppState>) -> Result<AccountDto, String> {
    let api = api_from_state(&state).await?;
    api.whoami().await
}

#[tauri::command]
fn has_token() -> Result<bool, String> {
    github::has_token()
}

#[tauri::command]
fn clear_token(state: State<'_, AppState>) -> Result<(), String> {
    // Remove the access token first. If the App refresh entry cannot be
    // removed, the app is already signed out of the access token; report the
    // leftover cleanup error instead of leaving a valid PAT behind.
    let token_result = github::clear_token();
    let app_result = auth::clear_app_session();
    state.set_token(None);
    match (token_result, app_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), _) => Err(e),
        (_, Err(e)) => Err(e),
    }
}

#[tauri::command]
fn save_llm_api_key(key: String) -> Result<(), String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Paste an LLM API key.".into());
    }
    auth::save_llm_api_key(key)
}

#[tauri::command]
fn has_llm_api_key() -> Result<bool, String> {
    auth::has_llm_api_key()
}

#[tauri::command]
fn clear_llm_api_key() -> Result<(), String> {
    auth::clear_llm_api_key()
}

#[tauri::command]
async fn list_repos(state: State<'_, AppState>) -> Result<Vec<RepoDto>, String> {
    let api = api_from_state(&state).await?;
    api.list_repos(50).await
}

#[tauri::command]
async fn list_prs(
    state: State<'_, AppState>,
    owner: String,
    name: String,
    limit: Option<u32>,
) -> Result<Vec<PrDto>, String> {
    let limit = limit.unwrap_or(30).clamp(1, 100);
    let api = api_from_state(&state).await?;
    api.list_prs(&owner, &name, limit).await
}

#[tauri::command]
async fn get_pr(
    state: State<'_, AppState>,
    owner: String,
    name: String,
    number: u64,
) -> Result<PrDetailDto, String> {
    let api = api_from_state(&state).await?;
    api.get_pr(&owner, &name, number).await
}

#[tauri::command]
fn locate_engine(engine: String) -> Result<String, String> {
    engine::resolve_engine(&engine)
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    let url = url.trim();
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Only http(s) links can be opened.".into());
    }
    opener::open_browser(url).map_err(|err| format!("could not open browser: {err}"))
}

#[tauri::command]
async fn test_llm_connection(
    engine: String,
    engine_args: Vec<String>,
    llm: engine::LlmSettings,
    app: tauri::AppHandle,
    run_id: String,
) -> Result<engine::RunOutputDto, String> {
    engine::llm_check(&engine, &engine_args, &llm, app, run_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn sweep(
    state: State<'_, AppState>,
    repo: String,
    limit: u32,
    workspace: Option<String>,
    engine: String,
    engine_args: Vec<String>,
    llm: engine::LlmSettings,
    app: tauri::AppHandle,
    run_id: String,
) -> Result<engine::RunOutputDto, String> {
    let token = token_from_state(&state)
        .await?
        .ok_or_else(|| "not signed in (no matching entry found in secure storage)".to_string())?;
    engine::sweep_review(
        &engine,
        &engine_args,
        &repo,
        limit,
        workspace.as_deref(),
        &llm,
        &token,
        app,
        run_id,
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn dry_run(
    state: State<'_, AppState>,
    repo: String,
    number: u64,
    workspace: Option<String>,
    engine: String,
    #[allow(non_snake_case)] engineArgs: Vec<String>,
    llm: engine::LlmSettings,
    app: tauri::AppHandle,
    run_id: String,
) -> Result<engine::RunOutputDto, String> {
    let token = token_from_state(&state)
        .await?
        .ok_or_else(|| "not signed in (no matching entry found in secure storage)".to_string())?;
    engine::dry_run_review(
        engine::DryRunArgs {
            repo,
            number,
            workspace,
            engine,
            engine_args: engineArgs,
            llm,
        },
        &token,
        app,
        run_id,
    )
    .await
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            save_token,
            start_github_app_login,
            poll_github_app_login,
            whoami,
            has_token,
            clear_token,
            save_llm_api_key,
            has_llm_api_key,
            clear_llm_api_key,
            list_repos,
            list_prs,
            get_pr,
            locate_engine,
            open_external,
            test_llm_connection,
            sweep,
            dry_run,
            engine::cancel_engine_run_command
        ])
        .run(tauri::generate_context!())
        .expect("failed to run app");
}

#[cfg(test)]
mod tests {
    use super::{device_error_is_terminal, is_verification_server_error};

    #[test]
    fn marks_only_terminal_device_errors_as_stop() {
        assert!(device_error_is_terminal("access_denied"));
        assert!(device_error_is_terminal("expired_token"));
        assert!(device_error_is_terminal("invalid_grant"));
        assert!(!device_error_is_terminal("authorization_pending"));
        assert!(!device_error_is_terminal("server_error"));
    }

    #[test]
    fn keeps_tokens_when_github_is_unavailable() {
        assert!(is_verification_server_error("GitHub API 500: server busy"));
        assert!(is_verification_server_error("network error: timed out"));
        assert!(!is_verification_server_error(
            "GitHub rejected the token (401): bad token"
        ));
        assert!(!is_verification_server_error(
            "GitHub forbidden the request (403): denied"
        ));
    }
}
