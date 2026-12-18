//! Apsis Console: a read-only Tauri front end over the GitHub API.
//!
//! The engine (Apsis/prbot) stays the only writer. This app reads repository and PR
//! metadata plus check runs, and never posts comments, labels, statuses, or commits.

pub mod auth;
pub mod engine;
pub mod github;

use github::{AccountDto, Api, PrDetailDto, PrDto, RepoDto};

#[tauri::command]
async fn save_token(token: String) -> Result<AccountDto, String> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("Paste a GitHub personal access token.".into());
    }

    github::save_token(&token)?;
    match Api::from_token(token.clone()).whoami().await {
        Ok(account) => Ok(account),
        Err(err) => {
            // Don't leave an unusable token in the keychain.
            let _ = github::clear_token();
            Err(err)
        }
    }
}

#[tauri::command]
async fn whoami() -> Result<AccountDto, String> {
    let api = Api::from_keyring()?;
    api.whoami().await
}

#[tauri::command]
fn has_token() -> Result<bool, String> {
    github::has_token()
}

#[tauri::command]
fn clear_token() -> Result<(), String> {
    github::clear_token()
}

#[tauri::command]
async fn list_repos() -> Result<Vec<RepoDto>, String> {
    let api = Api::from_keyring()?;
    api.list_repos(50).await
}

#[tauri::command]
async fn list_prs(owner: String, name: String, limit: Option<u32>) -> Result<Vec<PrDto>, String> {
    let limit = limit.unwrap_or(30).clamp(1, 100);
    let api = Api::from_keyring()?;
    api.list_prs(&owner, &name, limit).await
}

#[tauri::command]
async fn get_pr(owner: String, name: String, number: u64) -> Result<PrDetailDto, String> {
    let api = Api::from_keyring()?;
    api.get_pr(&owner, &name, number).await
}

#[tauri::command]
async fn dry_run(
    repo: String,
    number: u64,
    workspace: Option<String>,
    engine: String,
    #[allow(non_snake_case)] engineArgs: Vec<String>,
) -> Result<engine::RunOutputDto, String> {
    engine::dry_run_review(engine::DryRunArgs {
        repo,
        number,
        workspace,
        engine,
        engine_args: engineArgs,
    })
    .await
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            save_token,
            whoami,
            has_token,
            clear_token,
            list_repos,
            list_prs,
            get_pr,
            dry_run
        ])
        .run(tauri::generate_context!())
        .expect("failed to run app");
}
