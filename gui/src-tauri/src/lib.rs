//! Apsis Console: a read-only Tauri front end over the GitHub API.
//!
//! The engine (Apsis/prbot) stays the only writer. This app reads repository and PR
//! metadata plus check runs, and never posts comments, labels, statuses, or commits.

pub mod auth;
pub mod engine;
pub mod github;
pub mod host;

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::State;

use github::{AccountDto, Api, PrDetailDto, PrPageDto, RepoPageDto};
use host::HostProfile;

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

    /// Drop any pending device authorization so an in-flight poll cannot
    /// complete after the user cancelled or navigated away.
    fn cancel_pending_device(&self) {
        if let Ok(mut guard) = self.pending_device.lock() {
            *guard = None;
        }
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

/// The host profile that defines where this Console talks to GitHub and under
/// which keyring account its credential lives (#52). No configured profile
/// means GitHub.com; a corrupt entry is an error, never a silent fallback.
fn current_profile() -> Result<HostProfile, String> {
    Ok(auth::read_host_profile()?.unwrap_or_else(HostProfile::github))
}

fn current_credential_account() -> Result<String, String> {
    Ok(current_profile()?.credential_account())
}

fn stored_token(state: &AppState) -> Result<Option<String>, String> {
    if let Some(token) = state.token() {
        return Ok(Some(token));
    }
    match auth::read_token(&current_credential_account()?) {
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
    auth::save_token(&current_credential_account()?, &access)?;
    auth::save_app_session(&next_refresh, &client_id, expiry)?;
    state.set_token(Some(access.clone()));
    Ok(Some(access))
}

/// Decide what to do with a stored GitHub App session after a failed refresh.
///
/// A transient GitHub failure (5xx, network) must never destroy a still-valid
/// refresh credential: the next start should retry. A rejected credential
/// (`invalid_grant`, revoked App installation) cannot be recovered and must be
/// cleared so the user is asked to reauthorize.
fn refresh_failure_is_fatal(error: &str) -> bool {
    let lowered = error.to_lowercase();
    if lowered.contains("invalid_grant") || lowered.contains("bad_verification_code") {
        return true;
    }
    // A revoked installation or deleted App surfaces as 401/403 on refresh.
    is_reauthorization_required(error) || lowered.contains("401") || lowered.contains("403")
}

async fn token_from_state(state: &AppState) -> Result<Option<String>, String> {
    let token = stored_token(state)?;
    let Some(token) = token else {
        return Ok(None);
    };
    let needs_refresh = match auth::read_app_session()? {
        Some((_, _, expires_at)) => token_needs_refresh(expires_at, unix_now()),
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
    if !token_needs_refresh(expires_at, unix_now()) {
        return Ok(Some(token));
    }
    match refresh_access_token(state, refresh, client_id).await {
        Ok(Some(refreshed)) => Ok(Some(refreshed)),
        Ok(None) => Ok(None),
        Err(err) => {
            if refresh_failure_is_fatal(&err) {
                // The credential itself is rejected; the user must reauthorize.
                if let Ok(account) = current_credential_account() {
                    let _ = auth::clear_token(&account);
                }
                let _ = auth::clear_app_session();
                state.set_token(None);
                return Err(format!(
                    "{err}. Your GitHub App authorization is no longer valid; sign in again."
                ));
            }
            // Transient GitHub failure: keep the refresh credential so the next
            // attempt can retry with the same still-valid refresh token.
            Err(format!("{err}. Retry in a moment."))
        }
    }
}

/// An access token is refreshed slightly before it actually expires so a
/// request never races the expiry boundary.
fn token_needs_refresh(expires_at: u64, now: u64) -> bool {
    expires_at <= now.saturating_add(60)
}

async fn api_from_state(state: &AppState) -> Result<Api, String> {
    let profile = current_profile()?;
    token_from_state(state)
        .await?
        .map(|token| Api::with_token(profile, token))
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

/// Which credential the console is currently using.
///
/// The frontend only ever sees the *kind* of credential, never the token
/// itself. `pat` means a user-supplied personal access token, `github_app`
/// means a GitHub App device-flow session backed by a refresh token.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CredentialStatusDto {
    kind: String,
    /// Client ID of the GitHub App, when a GitHub App session is stored.
    client_id: Option<String>,
    /// Unix timestamp at which the current access token expires.
    expires_at: Option<u64>,
    /// Scopes the credential was granted, as reported by GitHub.
    scopes: Vec<String>,
    /// The repositories the credential can actually read.
    repositories: Vec<String>,
    /// False when the stored credential was rejected (revoked/expired and not
    /// refreshable), so the UI can say "reauthorize" instead of "signed in".
    valid: bool,
    /// Why the credential is unusable, when it is.
    error: Option<String>,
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

/// True while `pending` is still the device authorization the state tracks.
///
/// A cancel clears `pending_device`; a *different* login replaces it. Either
/// way the in-flight poll must stop, so it re-checks identity by device code
/// after the network round-trip rather than trusting a stale snapshot.
fn pending_device_still_tracked(state: &AppState, pending: &PendingDeviceAuth) -> bool {
    state
        .pending_device
        .lock()
        .ok()
        .and_then(|guard| {
            guard
                .as_ref()
                .map(|current| current.device_code == pending.device_code)
        })
        .unwrap_or(false)
}

/// GitHub returns `401` for revoked or expired tokens. The message must tell
/// the user whether to retry or to reauthorize, so classify it here.
fn is_reauthorization_required(error: &str) -> bool {
    error.contains("401") || error.to_lowercase().contains("bad credentials")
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
            // A cancel may have landed while this poll was in flight; a pending
            // login that is no longer tracked must not keep being polled.
            if !pending_device_still_tracked(&state, &pending) {
                return Err("GitHub App login was cancelled.".into());
            }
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
    // The user may have cancelled while this exchange was in flight. Saving the
    // token then would silently sign them back in after they pressed cancel.
    if !pending_device_still_tracked(&state, &pending) {
        return Err("GitHub App login was cancelled.".into());
    }
    auth::save_token(&current_credential_account()?, &access)?;
    auth::save_app_session(&refresh, &pending.client_id, expires_at)?;
    state.set_token(Some(access.clone()));
    *state
        .pending_device
        .lock()
        .map_err(|_| "device login state unavailable".to_string())? = None;

    match Api::with_token(current_profile()?, access).whoami().await {
        Ok(account) => Ok(DeviceAuthPollDto {
            complete: true,
            interval: pending.interval,
            account: Some(account),
        }),
        Err(err) => {
            if let Ok(account) = current_credential_account() {
                let _ = auth::clear_token(&account);
            }
            let _ = auth::clear_app_session();
            state.set_token(None);
            Err(err)
        }
    }
}

/// Report which credential the console is using, without exposing it.
///
/// The frontend uses this to label the sign-in method and to show the granted
/// permissions, so the user can confirm the App has read-only access.
#[tauri::command]
async fn credential_status(state: State<'_, AppState>) -> Result<CredentialStatusDto, String> {
    let app_session = auth::read_app_session()?;
    let token_present = stored_token(&state)?.is_some();

    let (kind, client_id, expires_at) = match app_session {
        Some((_, client_id, expires_at)) => ("github_app", Some(client_id), Some(expires_at)),
        None if token_present => ("pat", None, None),
        None => {
            return Ok(CredentialStatusDto {
                kind: "none".to_string(),
                client_id: None,
                expires_at: None,
                scopes: Vec::new(),
                repositories: Vec::new(),
                valid: false,
                error: None,
            })
        }
    };

    // Ask GitHub what the credential can actually reach. A failure here is not
    // an error of this command: it means the stored credential is rejected, so
    // report it as invalid and let the UI offer reauthorization.
    let (scopes, repositories, valid, error) = match api_from_state(&state).await {
        Ok(api) => match (api.token_scopes().await, api.reachable_repositories().await) {
            (Ok(scopes), Ok(repos)) => (scopes, repos, true, None),
            (Err(err), _) | (_, Err(err)) => (Vec::new(), Vec::new(), false, Some(err)),
        },
        Err(err) => (Vec::new(), Vec::new(), false, Some(err)),
    };

    Ok(CredentialStatusDto {
        kind: kind.to_string(),
        client_id,
        expires_at,
        scopes,
        repositories,
        valid,
        error,
    })
}

/// Cancel a pending GitHub App device authorization.
///
/// The device code is dropped from process memory so a late poll cannot
/// complete a login the user already abandoned.
#[tauri::command]
fn cancel_github_app_login(state: State<'_, AppState>) -> Result<(), String> {
    state.cancel_pending_device();
    Ok(())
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
    auth::save_token(&current_credential_account()?, &token)?;
    // Keep the token in memory for this session as well as the keyring, so the
    // first repository load does not depend on a second keyring read.
    state.set_token(Some(token.clone()));
    match Api::with_token(current_profile()?, token.clone())
        .whoami()
        .await
    {
        Ok(account) => Ok(account),
        Err(err) => {
            if is_verification_server_error(&err) {
                // A 5xx or network failure is not evidence that the token is
                // bad. Keep it so the next start can retry instead of forcing
                // the user to paste it again.
                return Err(format!("{err} Your token was saved; retry."));
            }
            // Don't leave an unusable token in the keychain or memory.
            if let Ok(account) = current_credential_account() {
                let _ = auth::clear_token(&account);
            }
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
    auth::has_token(&current_credential_account()?)
}

#[tauri::command]
fn get_github_host() -> Result<Option<HostProfile>, String> {
    auth::read_host_profile()
}

#[tauri::command]
fn set_github_host(input: String) -> Result<HostProfile, String> {
    let profile = HostProfile::parse(&input)?;
    auth::save_host_profile(&profile)?;
    Ok(profile)
}

#[tauri::command]
fn clear_token(state: State<'_, AppState>) -> Result<(), String> {
    // Remove the access token first. If the App refresh entry cannot be
    // removed, the app is already signed out of the access token; report the
    // leftover cleanup error instead of leaving a valid PAT behind.
    let token_result = auth::clear_token(&current_credential_account()?);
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
async fn list_repos(
    state: State<'_, AppState>,
    first: Option<u32>,
    after: Option<String>,
) -> Result<RepoPageDto, String> {
    let first = first.unwrap_or(50).clamp(1, 100);
    let api = api_from_state(&state).await?;
    api.list_repos_page(first, after).await
}

#[tauri::command]
async fn list_prs(
    state: State<'_, AppState>,
    owner: String,
    name: String,
    limit: Option<u32>,
    after: Option<String>,
) -> Result<PrPageDto, String> {
    let limit = limit.unwrap_or(30).clamp(1, 100);
    let api = api_from_state(&state).await?;
    api.list_prs_page(&owner, &name, limit, after).await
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
    force: bool,
    #[allow(non_snake_case)] freshModel: bool,
    #[allow(non_snake_case)] noLint: bool,
    app: tauri::AppHandle,
    run_id: String,
) -> Result<engine::DryRunResultDto, String> {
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
            force,
            fresh_model: freshModel,
            no_lint: noLint,
        },
        &token,
        app,
        run_id,
    )
    .await
}

/// Issue #49 — resolve trusted policy profiles through the engine's
/// `policy-resolve --json` so the Console is wired to the trusted resolver.
#[tauri::command]
async fn resolve_trusted_policy(
    state: State<'_, AppState>,
    engine: String,
    sources: Vec<String>,
) -> Result<serde_json::Value, String> {
    let token = token_from_state(&state)
        .await?
        .ok_or_else(|| "not signed in (no matching entry found in secure storage)".to_string())?;
    let out = engine::resolve_policy(&engine, &sources, &token).await?;
    if out.exit_code != Some(0) {
        let detail = out.stderr.trim();
        return Err(if detail.is_empty() {
            format!("policy-resolve exited with status {:?}", out.exit_code)
        } else {
            detail.to_string()
        });
    }
    serde_json::from_str(&out.stdout)
        .map_err(|err| format!("policy-resolve returned invalid JSON: {err}"))
}

/// Issue #64 — show the repository's merged review config via the engine's
/// `config --repo OWNER/REPO --ref BRANCH`, so users can see the effective config
/// a repo actually uses without leaving the Console.
#[tauri::command]
async fn repo_config(
    state: State<'_, AppState>,
    engine: String,
    engine_args: Vec<String>,
    repo: String,
    branch: String,
) -> Result<engine::RunOutputDto, String> {
    let token = token_from_state(&state)
        .await?
        .ok_or_else(|| "not signed in (no matching entry found in secure storage)".to_string())?;
    engine::repo_config(&engine, &engine_args, &repo, &branch, &token).await
}

/// Issue #64 — print the repository's pinned lint-tool pip specs via the engine's
/// `pins --workspace`. This reads local files only, so no sign-in is required.
#[tauri::command]
async fn repo_pins(
    engine: String,
    engine_args: Vec<String>,
    workspace: Option<String>,
) -> Result<engine::RunOutputDto, String> {
    engine::repo_pins(&engine, &engine_args, workspace.as_deref()).await
}

pub fn run() {
    tauri::Builder::default()
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            save_token,
            start_github_app_login,
            poll_github_app_login,
            cancel_github_app_login,
            credential_status,
            whoami,
            has_token,
            clear_token,
            get_github_host,
            set_github_host,
            resolve_trusted_policy,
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
            repo_config,
            repo_pins,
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
