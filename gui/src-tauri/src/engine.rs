//! Local engine bridge for dry runs.
//!
//! The app does not implement any review logic. A dry run is a subprocess of the
//! user's installed `apsis` engine with `--dry-run`, so checks, model calls, and
//! formatting are the real ones. The token goes to the child through the
//! environment, never through argv or the webview.

use serde::Serialize;
use std::time::Duration;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOutputDto {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRunArgs {
    pub repo: String,
    pub number: u64,
    pub workspace: Option<String>,
    pub engine: String,
    pub engine_args: Vec<String>,
}

/// Build the argv for `apsis`. Global options must precede the subcommand in
/// `prbot/cli.py`; the engine binary/args are already in `engine_args`.
pub fn dry_run_args(
    engine_args: &[String],
    repo: &str,
    number: u64,
    workspace: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = engine_args.to_vec();
    args.push("--dry-run".into());
    if let Some(workspace) = workspace.map(str::trim).filter(|w| !w.is_empty()) {
        args.push("--workspace".into());
        args.push(workspace.to_string());
    }
    args.push("review".into());
    args.push(repo.to_string());
    args.push(number.to_string());
    args
}

#[tauri::command]
pub async fn dry_run_review(args: DryRunArgs) -> Result<RunOutputDto, String> {
    let token = crate::auth::read_token()?;
    run_engine(args, &token).await
}

async fn run_engine(args: DryRunArgs, token: &str) -> Result<RunOutputDto, String> {
    let engine = args.engine.trim();
    if engine.is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    let repo = args.repo.trim();
    if repo.is_empty() {
        return Err("Repository is empty.".into());
    }

    let mut command = tokio::process::Command::new(engine);
    command
        .args(dry_run_args(
            &args.engine_args,
            repo,
            args.number,
            args.workspace.as_deref(),
        ))
        .env("GITHUB_TOKEN", token)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

    let output = tokio::time::timeout(Duration::from_secs(600), command.output())
        .await
        .map_err(|_| "The engine timed out after 10 minutes.".to_string())?
        .map_err(|err| format!("could not start engine '{engine}': {err}"))?;

    Ok(RunOutputDto {
        exit_code: output.status.code(),
        stdout: truncate(&output.stdout),
        stderr: truncate(&output.stderr),
    })
}

fn truncate(bytes: &[u8]) -> String {
    const LIMIT: usize = 200_000;
    let text = String::from_utf8_lossy(bytes);
    if text.len() <= LIMIT {
        return text.into_owned();
    }
    let mut end = LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…\n[output truncated]", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dry_run_args_put_global_flags_before_the_subcommand() {
        assert_eq!(
            dry_run_args(&["run".into(), "apsis".into()], "o/r", 42, None),
            ["run", "apsis", "--dry-run", "review", "o/r", "42"]
        );
        assert_eq!(
            dry_run_args(&[], "o/r", 7, Some("C:/repo")),
            ["--dry-run", "--workspace", "C:/repo", "review", "o/r", "7"]
        );
    }

    #[test]
    fn dry_run_args_ignore_blank_workspace() {
        assert_eq!(
            dry_run_args(&[], "o/r", 1, Some("   ")),
            ["--dry-run", "review", "o/r", "1"]
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn run_engine_passes_token_and_captures_output() {
        let out = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "cmd".into(),
                engine_args: vec!["/c".into(), "echo".into(), "%GITHUB_TOKEN%".into()],
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("test-token"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_passes_token_and_captures_output() {
        let out = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "sh".into(),
                engine_args: vec!["-c".into(), "echo \"$GITHUB_TOKEN\"".into()],
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("test-token"));
    }
}
