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
    pub llm: LlmSettings,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmSettings {
    pub base_url: String,
    pub provider: String,
    pub review_model: String,
    pub small_model: String,
    pub temperature: String,
}

fn non_empty(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// Apply the UI's LLM settings to the child process. The API key is read from
/// the OS keyring, never passed through the webview.
fn apply_llm_env(command: &mut tokio::process::Command, llm: &LlmSettings) {
    if let Some(base_url) = non_empty(&llm.base_url) {
        command.env("APSIS_LLM_BASE_URL", base_url);
    }
    if let Some(provider) = non_empty(&llm.provider) {
        command.env("APSIS_LLM_PROVIDER", provider);
    }
    if let Some(review_model) = non_empty(&llm.review_model) {
        command.env("APSIS_LLM_REVIEW_MODEL", review_model);
    }
    if let Some(small_model) = non_empty(&llm.small_model) {
        command.env("APSIS_LLM_SMALL_MODEL", small_model);
    }
    if let Some(temperature) = non_empty(&llm.temperature) {
        command.env("APSIS_LLM_TEMPERATURE", temperature);
    }

    let provider = non_empty(&llm.provider).unwrap_or("");
    if let Ok(key) = crate::auth::read_llm_api_key() {
        if !key.is_empty() {
            command.env("APSIS_LLM_API_KEY", &key);
            // Anthropic's SDK reads its credential from ANTHROPIC_API_KEY.
            let uses_anthropic = provider.eq_ignore_ascii_case("anthropic")
                || (provider.is_empty() && non_empty(&llm.base_url).is_none());
            if uses_anthropic {
                command.env("ANTHROPIC_API_KEY", &key);
            }
        }
    }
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
    apply_llm_env(&mut command, &args.llm);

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

    fn empty_llm() -> LlmSettings {
        LlmSettings {
            base_url: String::new(),
            provider: String::new(),
            review_model: String::new(),
            small_model: String::new(),
            temperature: String::new(),
        }
    }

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
                llm: empty_llm(),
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
                llm: empty_llm(),
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("test-token"));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn run_engine_passes_llm_settings() {
        let out = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "cmd".into(),
                engine_args: vec![
                    "/c".into(),
                    "echo".into(),
                    "%APSIS_LLM_BASE_URL%:%APSIS_LLM_REVIEW_MODEL%:%APSIS_LLM_TEMPERATURE%".into(),
                ],
                llm: LlmSettings {
                    base_url: "http://localhost:8000/v1".into(),
                    provider: "hermes".into(),
                    review_model: "test-review-model".into(),
                    small_model: String::new(),
                    temperature: "0.2".into(),
                },
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        let output = out.stdout.replace('\r', "");
        assert!(output.contains("http://localhost:8000/v1:test-review-model:0.2"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_passes_llm_settings_unix() {
        let out = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "sh".into(),
                engine_args: vec![
                    "-c".into(),
                    "printf '%s:%s:%s' \"$APSIS_LLM_BASE_URL\" \"$APSIS_LLM_REVIEW_MODEL\" \"$APSIS_LLM_TEMPERATURE\""
                        .into(),
                ],
                llm: LlmSettings {
                    base_url: "http://localhost:8000/v1".into(),
                    provider: "hermes".into(),
                    review_model: "test-review-model".into(),
                    small_model: String::new(),
                    temperature: "0.2".into(),
                },
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(
            out.stdout.trim(),
            "http://localhost:8000/v1:test-review-model:0.2"
        );
    }
}
