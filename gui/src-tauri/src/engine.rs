//! Local engine bridge for dry runs.
//!
//! The app does not implement any review logic. A dry run is a subprocess of the
//! user's installed `apsis` engine with `--dry-run`, so checks, model calls, and
//! formatting are the real ones. The token goes to the child through the
//! environment, never through argv or the webview.

use serde::Serialize;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Runtime};
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOutputDto {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EngineLogEvent {
    pub run_id: String,
    pub stream: String,
    pub text: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatusEvent {
    pub run_id: String,
    pub phase: String,
    pub message: String,
    pub exit_code: Option<i32>,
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

/// Build the argv for a repository-wide sweep. Global flags must precede the
/// subcommand; `--limit` belongs to `sweep`.
pub fn sweep_args(
    engine_args: &[String],
    repo: &str,
    limit: u32,
    workspace: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = engine_args.to_vec();
    args.push("--dry-run".into());
    if let Some(workspace) = workspace.map(str::trim).filter(|w| !w.is_empty()) {
        args.push("--workspace".into());
        args.push(workspace.to_string());
    }
    args.push("sweep".into());
    args.push(repo.to_string());
    args.push("--limit".into());
    args.push(limit.to_string());
    args
}

fn llm_check_args(engine_args: &[String]) -> Vec<String> {
    let mut args: Vec<String> = engine_args.to_vec();
    args.push("llm-check".into());
    args
}

#[tauri::command]
pub async fn dry_run_review(
    args: DryRunArgs,
    token: &str,
    app: AppHandle,
    run_id: String,
) -> Result<RunOutputDto, String> {
    let engine = args.engine.trim();
    if engine.is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    let repo = args.repo.trim();
    if repo.is_empty() {
        return Err("Repository is empty.".into());
    }
    run_engine_command(
        engine,
        dry_run_args(
            &args.engine_args,
            repo,
            args.number,
            args.workspace.as_deref(),
        ),
        &args.llm,
        Some(token),
        Some((&app, &run_id)),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn sweep_review(
    engine: &str,
    engine_args: &[String],
    repo: &str,
    limit: u32,
    workspace: Option<&str>,
    llm: &LlmSettings,
    token: &str,
    app: AppHandle,
    run_id: String,
) -> Result<RunOutputDto, String> {
    if engine.trim().is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    if repo.trim().is_empty() {
        return Err("Repository is empty.".into());
    }
    run_engine_command(
        engine,
        sweep_args(engine_args, repo, limit, workspace),
        llm,
        Some(token),
        Some((&app, &run_id)),
    )
    .await
}

pub async fn llm_check(
    engine: &str,
    engine_args: &[String],
    llm: &LlmSettings,
    app: AppHandle,
    run_id: String,
) -> Result<RunOutputDto, String> {
    if engine.trim().is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    run_engine_command(
        engine,
        llm_check_args(engine_args),
        llm,
        None,
        Some((&app, &run_id)),
    )
    .await
}

fn find_in_path(command: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        let candidate = dir.join(command);
        if candidate.is_file() {
            return Some(candidate.display().to_string());
        }
        if cfg!(windows) {
            for ext in ["exe", "cmd", "bat", "ps1"] {
                let candidate = dir.join(format!("{command}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate.display().to_string());
                }
            }
        }
    }
    None
}

fn engine_candidates(command: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let name = if command.to_lowercase().ends_with(suffix) {
        command.to_string()
    } else {
        format!("{command}{suffix}")
    };

    if cfg!(windows) {
        if let Some(local) = env::var_os("LOCALAPPDATA") {
            let local = PathBuf::from(local);
            let python = local.join("Programs/Python");
            if let Ok(entries) = fs::read_dir(&python) {
                for entry in entries.flatten() {
                    out.push(entry.path().join("Scripts").join(&name));
                }
            }
            out.push(local.join("Programs/Python/Python313/Scripts").join(&name));
        }
        if let Some(appdata) = env::var_os("APPDATA") {
            out.push(PathBuf::from(appdata).join("Python/Scripts").join(&name));
        }
        if let Some(profile) = env::var_os("USERPROFILE") {
            out.push(PathBuf::from(profile).join(".local/bin").join(&name));
        }
        if let Ok(exe) = env::current_exe() {
            if let Some(dir) = exe.parent() {
                out.push(dir.join("engine").join(&name));
                out.push(dir.join(&name));
                out.push(dir.join("../engine").join(&name));
            }
        }
    } else {
        if let Some(profile) = env::var_os("HOME") {
            out.push(PathBuf::from(profile).join(".local/bin").join(command));
        }
        out.push(PathBuf::from("/usr/local/bin").join(command));
        out.push(PathBuf::from("/opt/homebrew/bin").join(command));
    }
    out
}

/// Resolve a user-facing engine command to an existing executable. Tauri
/// processes often inherit a smaller PATH than an interactive shell, so a
/// `pip install --user` or `uv tool install` binary in a standard location is
/// accepted too.
pub fn resolve_engine(command: &str) -> Result<String, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    if Path::new(trimmed).is_file() {
        return Ok(trimmed.to_string());
    }
    if let Some(found) = find_in_path(trimmed) {
        return Ok(found);
    }
    for candidate in engine_candidates(trimmed) {
        if candidate.is_file() {
            return Ok(candidate.display().to_string());
        }
    }
    Err(format!(
        "could not start engine '{trimmed}': program not found. Install the engine with `pip install .` \
         or `uv tool install .`, or set Engine to the full path to apsis (for example a virtualenv's \
         Scripts/apsis.exe)."
    ))
}

#[cfg(test)]
async fn run_engine(args: DryRunArgs, token: &str) -> Result<RunOutputDto, String> {
    let engine = args.engine.trim();
    if engine.is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    let repo = args.repo.trim();
    if repo.is_empty() {
        return Err("Repository is empty.".into());
    }

    run_engine_command(
        engine,
        dry_run_args(
            &args.engine_args,
            repo,
            args.number,
            args.workspace.as_deref(),
        ),
        &args.llm,
        Some(token),
        None,
    )
    .await
}

fn emit_status<R: Runtime>(
    app: &AppHandle<R>,
    run_id: &str,
    phase: &str,
    message: String,
    exit_code: Option<i32>,
) {
    let _ = app.emit(
        "apsis-engine-status",
        EngineStatusEvent {
            run_id: run_id.to_string(),
            phase: phase.to_string(),
            message,
            exit_code,
        },
    );
}

async fn pump_stream<R, Reader>(
    reader: Reader,
    buffer: Arc<Mutex<Vec<u8>>>,
    app: AppHandle<R>,
    run_id: String,
    stream: &'static str,
) where
    R: Runtime,
    Reader: tokio::io::AsyncRead + Unpin,
{
    let mut reader = BufReader::new(reader);
    let mut chunk = Vec::new();
    loop {
        chunk.clear();
        match reader.read_until(b'\n', &mut chunk).await {
            Ok(0) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&chunk);
                let trimmed = text.trim_end_matches(['\r', '\n']);
                if !trimmed.is_empty() {
                    let _ = app.emit(
                        "apsis-engine-log",
                        EngineLogEvent {
                            run_id: run_id.clone(),
                            stream: stream.to_string(),
                            text: trimmed.to_string(),
                        },
                    );
                }
                buffer.lock().unwrap().extend_from_slice(&chunk);
            }
            Err(_) => break,
        }
    }
}

async fn run_engine_stream<R: Runtime>(
    mut command: tokio::process::Command,
    app: &AppHandle<R>,
    run_id: &str,
) -> Result<RunOutputDto, String> {
    emit_status(app, run_id, "starting", "Starting engine…".into(), None);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            emit_status(
                app,
                run_id,
                "error",
                format!("Could not start engine: {err}"),
                None,
            );
            return Err(format!("could not start engine: {err}"));
        }
    };

    let Some(stdout) = child.stdout.take() else {
        emit_status(
            app,
            run_id,
            "error",
            "Engine did not expose stdout.".into(),
            None,
        );
        return Err("engine did not expose stdout".into());
    };
    let Some(stderr) = child.stderr.take() else {
        emit_status(
            app,
            run_id,
            "error",
            "Engine did not expose stderr.".into(),
            None,
        );
        return Err("engine did not expose stderr".into());
    };

    let stdout_buf = Arc::new(Mutex::new(Vec::new()));
    let stderr_buf = Arc::new(Mutex::new(Vec::new()));
    let stdout_task = tokio::spawn(pump_stream(
        stdout,
        stdout_buf.clone(),
        app.clone(),
        run_id.to_string(),
        "stdout",
    ));
    let stderr_task = tokio::spawn(pump_stream(
        stderr,
        stderr_buf.clone(),
        app.clone(),
        run_id.to_string(),
        "stderr",
    ));

    let status = match tokio::time::timeout(Duration::from_secs(600), child.wait()).await {
        Ok(Ok(status)) => status,
        Ok(Err(err)) => {
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            emit_status(
                app,
                run_id,
                "error",
                format!("Could not wait for engine: {err}"),
                None,
            );
            return Err(format!("could not wait for engine: {err}"));
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            let _ = stdout_task.await;
            let _ = stderr_task.await;
            emit_status(
                app,
                run_id,
                "error",
                "The engine timed out after 10 minutes.".to_string(),
                None,
            );
            return Err("The engine timed out after 10 minutes.".to_string());
        }
    };
    let _ = stdout_task.await;
    let _ = stderr_task.await;

    let code = status.code();
    emit_status(
        app,
        run_id,
        "finished",
        format!("Engine exited with code {code:?}"),
        code,
    );

    let stdout = stdout_buf.lock().unwrap();
    let stderr = stderr_buf.lock().unwrap();
    Ok(RunOutputDto {
        exit_code: code,
        stdout: truncate(&stdout),
        stderr: truncate(&stderr),
    })
}

async fn run_engine_command(
    engine: &str,
    args: Vec<String>,
    llm: &LlmSettings,
    token: Option<&str>,
    stream: Option<(&AppHandle, &str)>,
) -> Result<RunOutputDto, String> {
    let engine = resolve_engine(engine)?;

    let mut command = tokio::process::Command::new(&engine);
    command.args(args);
    if let Some(token) = token {
        command.env("GITHUB_TOKEN", token);
    }
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    apply_llm_env(&mut command, llm);

    if let Some((app, run_id)) = stream {
        return run_engine_stream(command, app, run_id).await;
    }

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
    fn sweep_args_put_global_flags_before_the_subcommand() {
        assert_eq!(
            sweep_args(&["run".into(), "apsis".into()], "o/r", 5, None),
            ["run", "apsis", "--dry-run", "sweep", "o/r", "--limit", "5"]
        );
        assert_eq!(
            sweep_args(&[], "o/r", 3, Some("C:/repo")),
            [
                "--dry-run",
                "--workspace",
                "C:/repo",
                "sweep",
                "o/r",
                "--limit",
                "3"
            ]
        );
    }

    #[test]
    fn llm_check_appends_the_subcommand() {
        assert_eq!(
            llm_check_args(&["run".into(), "apsis".into()]),
            ["run", "apsis", "llm-check"]
        );
        assert_eq!(llm_check_args(&[]), ["llm-check"]);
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

    #[cfg(all(test, feature = "test"))]
    #[tokio::test]
    async fn run_engine_stream_collects_output() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let mut command = if cfg!(windows) {
            tokio::process::Command::new("cmd")
        } else {
            tokio::process::Command::new("sh")
        };
        if cfg!(windows) {
            command.args(["/C", "echo out-line & echo err-line 1>&2"]);
        } else {
            command.args(["-c", "printf 'out-line\n'; printf 'err-line\n' >&2"]);
        }
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());
        let out = run_engine_stream(command, &handle, "test-run")
            .await
            .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("out-line"), "stdout: {}", out.stdout);
        assert!(out.stderr.contains("err-line"), "stderr: {}", out.stderr);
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
