//! Local engine bridge for dry runs.
//!
//! The app does not implement any review logic. A dry run is a subprocess of the
//! user's installed `apsis` engine with `--dry-run`, so checks, model calls, and
//! formatting are the real ones. The token goes to the child through the
//! environment, never through argv or the webview.

use serde::Serialize;
use std::collections::HashMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Runtime};
use tokio::io::{AsyncReadExt, BufReader};
use tokio::sync::Mutex as TokioMutex;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOutputDto {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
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

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LlmSettings {
    pub base_url: String,
    pub provider: String,
    pub review_model: String,
    pub small_model: String,
    pub temperature: String,
}

const DEFAULT_CAPTURE_LIMIT: usize = 200_000;
const MIN_CAPTURE_LIMIT: usize = 1024;
const MAX_CAPTURE_LIMIT: usize = 10_000_000;
const READ_CHUNK_SIZE: usize = 8 * 1024;
const MAX_LINE_BYTES: usize = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const DEFAULT_RUN_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Clone, Copy)]
pub struct EngineLimits {
    pub stdout_limit: usize,
    pub stderr_limit: usize,
    pub timeout: Duration,
}

impl Default for EngineLimits {
    fn default() -> Self {
        Self {
            stdout_limit: DEFAULT_CAPTURE_LIMIT,
            stderr_limit: DEFAULT_CAPTURE_LIMIT,
            timeout: DEFAULT_RUN_TIMEOUT,
        }
    }
}

impl EngineLimits {
    fn from_env() -> Self {
        fn limit(name: &str, default: usize) -> usize {
            env::var(name)
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|value| (*value).clamp(MIN_CAPTURE_LIMIT, MAX_CAPTURE_LIMIT) == *value)
                .unwrap_or(default)
        }
        fn timeout(name: &str, default: Duration) -> Duration {
            env::var(name)
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .filter(|seconds| *seconds > 0)
                .map(Duration::from_secs)
                .unwrap_or(default)
        }
        Self {
            stdout_limit: limit("APSIS_ENGINE_STDOUT_LIMIT", DEFAULT_CAPTURE_LIMIT),
            stderr_limit: limit("APSIS_ENGINE_STDERR_LIMIT", DEFAULT_CAPTURE_LIMIT),
            timeout: timeout("APSIS_ENGINE_TIMEOUT_SECS", DEFAULT_RUN_TIMEOUT),
        }
    }
}

/// Keeps a bounded head/tail excerpt instead of accumulating an unbounded
/// stream. The buffer never exceeds its limit; bytes that do not fit are
/// counted in the omitted total so the UI can explain the truncation.
struct CaptureBuffer {
    head: Mutex<Vec<u8>>,
    tail: Mutex<Vec<u8>>,
    limit: usize,
    head_limit: usize,
    tail_limit: usize,
    total: AtomicUsize,
    warned: AtomicBool,
}

impl CaptureBuffer {
    fn new(limit: usize) -> Self {
        let limit = limit.clamp(MIN_CAPTURE_LIMIT, MAX_CAPTURE_LIMIT);
        let head_limit = (limit / 3).max(1);
        let tail_limit = limit - head_limit;
        Self {
            head: Mutex::new(Vec::new()),
            tail: Mutex::new(Vec::new()),
            limit,
            head_limit,
            tail_limit,
            total: AtomicUsize::new(0),
            warned: AtomicBool::new(false),
        }
    }

    fn push(&self, chunk: &[u8]) {
        self.total.fetch_add(chunk.len(), Ordering::Relaxed);
        let mut head = self.head.lock().unwrap_or_else(|error| error.into_inner());
        let mut tail = self.tail.lock().unwrap_or_else(|error| error.into_inner());
        let mut data = chunk;
        if head.len() < self.head_limit {
            let take = data.len().min(self.head_limit - head.len());
            head.extend_from_slice(&data[..take]);
            data = &data[take..];
        }
        if !data.is_empty() {
            tail.extend_from_slice(data);
            let excess = tail.len().saturating_sub(self.tail_limit);
            if excess > 0 {
                tail.drain(0..excess);
            }
        }
    }

    fn render(&self) -> (String, bool) {
        let head = self.head.lock().unwrap_or_else(|error| error.into_inner());
        let tail = self.tail.lock().unwrap_or_else(|error| error.into_inner());
        let total = self.total.load(Ordering::Relaxed);
        let stored = head.len() + tail.len();
        let omitted = total.saturating_sub(stored);
        let mut text = String::from_utf8_lossy(&head).into_owned();
        if omitted > 0 {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str("…\n");
            text.push_str(&String::from_utf8_lossy(&tail));
            text.push_str(&format!(
                "\n[output truncated: {omitted} bytes omitted of {total} bytes captured]"
            ));
        } else {
            text.push_str(&String::from_utf8_lossy(&tail));
        }
        (redact_text(&text), omitted > 0)
    }

    fn take_warning(&self) -> Option<String> {
        if self.total.load(Ordering::Relaxed) <= self.limit {
            return None;
        }
        if self.warned.swap(true, Ordering::AcqRel) {
            return None;
        }
        let total = self.total.load(Ordering::Relaxed);
        let stored = self.head.lock().unwrap_or_else(|e| e.into_inner()).len()
            + self.tail.lock().unwrap_or_else(|e| e.into_inner()).len();
        Some(format!(
            "Engine output exceeded the {}-byte capture limit; {} bytes omitted. The final output shows the head and tail.",
            self.limit,
            total.saturating_sub(stored)
        ))
    }
}

fn token_end(line: &str, start: usize) -> usize {
    let bytes = line.as_bytes();
    let mut index = start;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() || byte == b'"' || byte == b'\'' {
            break;
        }
        index += 1;
    }
    index
}

fn find_secret(line: &str) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let mut consider = |start: usize, end: usize| {
        if end > start {
            best = match best {
                Some((current_start, _)) if current_start <= start => best,
                _ => Some((start, end - start)),
            };
        }
    };

    for prefix in [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xoxr-",
        "xoxa-",
        "xoxap-",
    ] {
        if let Some(index) = line.find(prefix) {
            let end = token_end(line, index + prefix.len());
            consider(index, end);
        }
    }
    if let Some(index) = line.find("sk-") {
        let end = token_end(line, index + 3);
        if end - index >= 20 {
            consider(index, end);
        }
    }
    if let Some(index) = line.find("AKIA") {
        let end = token_end(line, index + 4);
        if end - index >= 20 {
            consider(index, end);
        }
    }
    if let Some(index) = line.find("Bearer ") {
        let start = index + "Bearer ".len();
        let end = token_end(line, start);
        consider(start, end);
    }

    let lower = line.to_ascii_lowercase();
    for key in [
        "github_token",
        "token",
        "api_key",
        "apikey",
        "secret",
        "password",
        "passwd",
    ] {
        let mut search = 0;
        while let Some(relative) = lower[search..].find(key) {
            let index = search + relative;
            let before_ok = index == 0 || {
                let previous = line.as_bytes()[index - 1];
                !previous.is_ascii_alphanumeric() && previous != b'_'
            };
            let after_key = index + key.len();
            let mut cursor = after_key;
            while cursor < line.len() && line.as_bytes()[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if before_ok
                && cursor < line.len()
                && (line.as_bytes()[cursor] == b'=' || line.as_bytes()[cursor] == b':')
            {
                let mut value = cursor + 1;
                while value < line.len() && line.as_bytes()[value].is_ascii_whitespace() {
                    value += 1;
                }
                let end = token_end(line, value);
                if end > value {
                    consider(index, end);
                }
            }
            search = after_key;
        }
    }
    best
}

fn redact_line(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((start, length)) = find_secret(rest) {
        result.push_str(&rest[..start]);
        result.push_str("***");
        rest = &rest[start + length..];
    }
    result.push_str(rest);
    result
}

fn redact_text(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    for (index, line) in input.split_inclusive('\n').enumerate() {
        if index > 0 {
            result.push('\n');
        }
        let (body, ending) = match line.strip_suffix('\n') {
            Some(stripped) => match stripped.strip_suffix('\r') {
                Some(body) => (body, "\r\n"),
                None => (stripped, "\n"),
            },
            None => (line, ""),
        };
        result.push_str(&redact_line(body));
        result.push_str(ending);
    }
    result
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

/// Engine children start from a cleared environment (#36). The desktop GUI can
/// hold ambient credentials (other API keys, cloud tokens) that must never
/// reach an arbitrary engine executable; only these OS/transport essentials
/// are copied across. Credentials the run actually needs (GitHub token, LLM
/// key) are attached explicitly afterwards.
fn env_allowlist(windows: bool) -> &'static [&'static str] {
    if windows {
        &[
            "PATH",
            "SYSTEMROOT",
            "SYSTEMDRIVE",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
            "PROGRAMFILES",
            "PROGRAMFILES(X86)",
            "COMMONPROGRAMFILES",
            "TEMP",
            "TMP",
            "HOMEDRIVE",
            "HOMEPATH",
        ]
    } else {
        &[
            "PATH",
            "HOME",
            "LANG",
            "LC_ALL",
            "TZ",
            "TMPDIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "SSL_CERT_FILE",
            "SSL_CERT_DIR",
        ]
    }
}

/// Case handling matches the platform: Windows variable names are
/// case-insensitive, POSIX ones match exactly. Pure so tests pin both modes.
fn allowlist_key_matches(windows: bool, actual: &str, wanted: &str) -> bool {
    if windows {
        actual.eq_ignore_ascii_case(wanted)
    } else {
        actual == wanted
    }
}

/// Select the ambient variables allowed to cross into the child process. Pure
/// over an explicit map so a test can prove unrelated secrets are dropped.
#[cfg(test)]
fn select_allowlisted_env(ambient: &[(String, String)], windows: bool) -> Vec<(&str, &str)> {
    let allowlist = env_allowlist(windows);
    ambient
        .iter()
        .filter(|(key, _)| {
            allowlist
                .iter()
                .any(|wanted| allowlist_key_matches(windows, key, wanted))
        })
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect()
}

fn apply_env_allowlist(command: &mut tokio::process::Command) {
    command.env_clear();
    let ambient: Vec<(OsString, OsString)> = env::vars_os().collect();
    for key in env_allowlist(cfg!(windows)) {
        if let Some((_, value)) = ambient.iter().find(|(actual, _)| {
            actual
                .to_str()
                .map(|text| allowlist_key_matches(cfg!(windows), text, key))
                .unwrap_or(false)
        }) {
            command.env(key, value);
        }
    }
}

/// Launching through a shell or interpreter would let the engine string mutate
/// into arbitrary-code execution. The GUI launches one executable directly;
/// these names are refused unless the operator explicitly opts in (#36).
fn is_interpreter_engine(path: &str) -> bool {
    // Split on both separators so a Windows-style path is recognised on any
    // host, and refuse the union of platform interpreter names (fail-closed).
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        name.as_str(),
        "sh" | "bash"
            | "dash"
            | "zsh"
            | "fish"
            | "ksh"
            | "csh"
            | "tcsh"
            | "python"
            | "python3"
            | "node"
            | "deno"
            | "ruby"
            | "perl"
            | "powershell"
            | "pwsh"
            | "cmd"
            | "wscript"
            | "cscript"
            | "sh.exe"
            | "bash.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "powershell_ise.exe"
            | "pwsh.exe"
            | "wscript.exe"
            | "cscript.exe"
    )
}

fn interpreter_allowed() -> bool {
    matches!(
        env::var("APSIS_ENGINE_ALLOW_INTERPRETER").ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    )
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

/// Issue #64 — build the argv for the engine's `config --repo OWNER/REPO --ref BRANCH`,
/// which fetches and merges the repository's review config from GitHub.
pub fn repo_config_args(engine_args: &[String], repo: &str, branch: &str) -> Vec<String> {
    let mut args: Vec<String> = engine_args.to_vec();
    args.push("config".into());
    args.push("--repo".into());
    args.push(repo.to_string());
    args.push("--ref".into());
    args.push(branch.to_string());
    args
}

/// Issue #64 — build the argv for the engine's `pins --workspace PATH`, which prints
/// the pip specs for the repository's pinned lint tools. `--workspace` is a global
/// flag, so it must precede the subcommand.
pub fn pins_args(engine_args: &[String], workspace: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = engine_args.to_vec();
    if let Some(workspace) = workspace.map(str::trim).filter(|w| !w.is_empty()) {
        args.push("--workspace".into());
        args.push(workspace.to_string());
    }
    args.push("pins".into());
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
/// Issue #49 — run `apsis policy-resolve --json --source SPEC…` through the
/// allowlisted engine launcher so Console profiles resolve against trusted,
/// pinned sources instead of local heuristics alone.
pub async fn resolve_policy(
    engine: &str,
    sources: &[String],
    token: &str,
) -> Result<RunOutputDto, String> {
    if engine.trim().is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    if sources.is_empty() {
        return Err("Add at least one trusted source (label=owner/repo:path[@ref]).".into());
    }
    let mut args = vec!["policy-resolve".to_string(), "--json".to_string()];
    for spec in sources {
        if spec.trim().is_empty() {
            return Err("Trusted source specs cannot be empty.".into());
        }
        args.push(format!("--source={}", spec.trim()));
    }
    run_engine_command(engine, args, &LlmSettings::default(), Some(token), None).await
}

/// Issue #64 — read the repository's merged review config through the engine's
/// `config --repo OWNER/REPO --ref BRANCH`, so the Console can show the effective
/// config a repo actually uses (its checked-in file merged over the defaults).
pub async fn repo_config(
    engine: &str,
    engine_args: &[String],
    repo: &str,
    branch: &str,
    token: &str,
) -> Result<RunOutputDto, String> {
    if engine.trim().is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    if repo.trim().is_empty() {
        return Err("Repository is empty.".into());
    }
    if branch.trim().is_empty() {
        return Err("Branch is empty.".into());
    }
    run_engine_command(
        engine,
        repo_config_args(engine_args, repo, branch),
        &LlmSettings::default(),
        Some(token),
        None,
    )
    .await
}

/// Issue #64 — print the repository's pinned lint-tool pip specs through the engine's
/// `pins --workspace PATH`. This reads local files only, so no token is required.
pub async fn repo_pins(
    engine: &str,
    engine_args: &[String],
    workspace: Option<&str>,
) -> Result<RunOutputDto, String> {
    if engine.trim().is_empty() {
        return Err("Enter the engine command, for example apsis.".into());
    }
    run_engine_command(
        engine,
        pins_args(engine_args, workspace),
        &LlmSettings::default(),
        None,
        None,
    )
    .await
}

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
    app: Option<&AppHandle<R>>,
    run_id: &str,
    phase: &str,
    message: String,
    exit_code: Option<i32>,
) {
    if let Some(app) = app {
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
}

fn emit_log<R: Runtime>(
    app: Option<&AppHandle<R>>,
    run_id: &str,
    stream: &'static str,
    text: String,
) {
    if let Some(app) = app {
        let _ = app.emit(
            "apsis-engine-log",
            EngineLogEvent {
                run_id: run_id.to_string(),
                stream: stream.to_string(),
                text,
            },
        );
    }
}

fn truncate_chars(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

async fn pump_stream<R: Runtime>(
    reader: impl tokio::io::AsyncRead + Unpin,
    buffer: Arc<CaptureBuffer>,
    app: Option<AppHandle<R>>,
    run_id: String,
    stream: &'static str,
) {
    let mut reader = BufReader::new(reader);
    let mut chunk = vec![0u8; READ_CHUNK_SIZE];
    let mut line = Vec::new();
    loop {
        let read = match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => read,
            Err(_) => break,
        };
        let mut start = 0;
        for index in 0..read {
            if chunk[index] == b'\n' {
                line.extend_from_slice(&chunk[start..=index]);
                let text = redact_text(&String::from_utf8_lossy(&line));
                let trimmed = text.trim_end_matches(['\r', '\n']);
                if !trimmed.is_empty() {
                    emit_log(app.as_ref(), &run_id, stream, trimmed.to_string());
                }
                buffer.push(text.as_bytes());
                line.clear();
                if let Some(message) = buffer.take_warning() {
                    emit_status(app.as_ref(), &run_id, "warning", message, None);
                }
                start = index + 1;
            }
        }
        line.extend_from_slice(&chunk[start..read]);
        if line.len() > MAX_LINE_BYTES {
            let text = redact_text(&String::from_utf8_lossy(&line));
            let trimmed = text.trim_end_matches(['\r', '\n']);
            let safe = truncate_chars(trimmed, MAX_LINE_BYTES);
            if !safe.is_empty() {
                emit_log(
                    app.as_ref(),
                    &run_id,
                    stream,
                    format!("{safe}\n[line truncated]"),
                );
            }
            buffer.push(format!("{safe}\n").as_bytes());
            line.clear();
            if let Some(message) = buffer.take_warning() {
                emit_status(app.as_ref(), &run_id, "warning", message, None);
            }
        }
    }
    if !line.is_empty() {
        let text = redact_text(&String::from_utf8_lossy(&line));
        let trimmed = text.trim_end_matches(['\r', '\n']);
        if !trimmed.is_empty() {
            emit_log(app.as_ref(), &run_id, stream, trimmed.to_string());
        }
        buffer.push(text.as_bytes());
        if let Some(message) = buffer.take_warning() {
            emit_status(app.as_ref(), &run_id, "warning", message, None);
        }
    }
}

struct EngineRun {
    child: TokioMutex<Option<tokio::process::Child>>,
    cancelled: AtomicBool,
}

static ENGINE_RUNS: OnceLock<Mutex<HashMap<String, Arc<EngineRun>>>> = OnceLock::new();

fn engine_runs() -> &'static Mutex<HashMap<String, Arc<EngineRun>>> {
    ENGINE_RUNS.get_or_init(|| Mutex::new(HashMap::new()))
}

struct RunGuard {
    run_id: String,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        engine_runs()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.run_id);
    }
}

enum WaitOutcome {
    Exited(std::process::ExitStatus),
    Cancelled,
    TimedOut,
    Failed(String),
}

async fn wait_for_run(run: &Arc<EngineRun>, timeout: Duration) -> WaitOutcome {
    let deadline = Instant::now() + timeout;
    loop {
        if run.cancelled.load(Ordering::SeqCst) {
            let child = run.child.lock().await.take();
            if let Some(mut child) = child {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            return WaitOutcome::Cancelled;
        }

        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let child = run.child.lock().await.take();
            if let Some(mut child) = child {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            return WaitOutcome::TimedOut;
        }

        let status = {
            let mut slot = run.child.lock().await;
            match slot.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(Some(status)) => Some(status),
                    Ok(None) => None,
                    Err(error) => {
                        slot.take();
                        return WaitOutcome::Failed(error.to_string());
                    }
                },
                None => return WaitOutcome::Cancelled,
            }
        };
        if let Some(status) = status {
            return WaitOutcome::Exited(status);
        }
        tokio::time::sleep(remaining.min(POLL_INTERVAL)).await;
    }
}

async fn join_pumps(
    stdout: tokio::task::JoinHandle<()>,
    stderr: tokio::task::JoinHandle<()>,
) -> Result<(), String> {
    let stdout_abort = stdout.abort_handle();
    let stderr_abort = stderr.abort_handle();
    let watchdog = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        stdout_abort.abort();
        stderr_abort.abort();
    });
    let stdout = stdout
        .await
        .map_err(|error| format!("engine stdout reader failed: {error}"));
    let stderr = stderr
        .await
        .map_err(|error| format!("engine stderr reader failed: {error}"));
    watchdog.abort();
    let _ = watchdog.await;
    stdout.map(|_| ())?;
    stderr.map(|_| ())?;
    Ok(())
}

async fn run_engine_stream<R: Runtime>(
    mut command: tokio::process::Command,
    app: Option<AppHandle<R>>,
    run_id: &str,
    limits: EngineLimits,
) -> Result<RunOutputDto, String> {
    emit_status(
        app.as_ref(),
        run_id,
        "starting",
        format!(
            "Starting engine: {}",
            command.as_std().get_program().to_string_lossy()
        ),
        None,
    );

    let child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            emit_status(
                app.as_ref(),
                run_id,
                "error",
                format!("Could not start engine: {error}"),
                None,
            );
            return Err(format!("could not start engine: {error}"));
        }
    };

    let run = Arc::new(EngineRun {
        child: TokioMutex::new(Some(child)),
        cancelled: AtomicBool::new(false),
    });
    engine_runs()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .insert(run_id.to_string(), run.clone());
    let _guard = RunGuard {
        run_id: run_id.to_string(),
    };

    let stdout = {
        let mut slot = run.child.lock().await;
        let child = slot
            .as_mut()
            .ok_or_else(|| "engine run disappeared".to_string())?;
        child
            .stdout
            .take()
            .ok_or_else(|| "Engine did not expose stdout.".to_string())?
    };
    let stderr = {
        let mut slot = run.child.lock().await;
        let child = slot
            .as_mut()
            .ok_or_else(|| "engine run disappeared".to_string())?;
        child
            .stderr
            .take()
            .ok_or_else(|| "Engine did not expose stderr.".to_string())?
    };

    let stdout_buffer = Arc::new(CaptureBuffer::new(limits.stdout_limit));
    let stderr_buffer = Arc::new(CaptureBuffer::new(limits.stderr_limit));
    let stdout_task = tokio::spawn(pump_stream(
        stdout,
        stdout_buffer.clone(),
        app.clone(),
        run_id.to_string(),
        "stdout",
    ));
    let stderr_task = tokio::spawn(pump_stream(
        stderr,
        stderr_buffer.clone(),
        app.clone(),
        run_id.to_string(),
        "stderr",
    ));

    let status = match wait_for_run(&run, limits.timeout).await {
        WaitOutcome::Exited(status) => status,
        WaitOutcome::Cancelled => {
            let _ = join_pumps(stdout_task, stderr_task).await;
            emit_status(
                app.as_ref(),
                run_id,
                "cancelled",
                "Engine cancelled by user.".to_string(),
                None,
            );
            return Err("Engine cancelled by user.".to_string());
        }
        WaitOutcome::TimedOut => {
            let _ = join_pumps(stdout_task, stderr_task).await;
            emit_status(
                app.as_ref(),
                run_id,
                "error",
                "The engine timed out after 10 minutes.".to_string(),
                None,
            );
            return Err("The engine timed out after 10 minutes.".to_string());
        }
        WaitOutcome::Failed(error) => {
            let _ = join_pumps(stdout_task, stderr_task).await;
            emit_status(
                app.as_ref(),
                run_id,
                "error",
                format!("Could not wait for engine: {error}"),
                None,
            );
            return Err(format!("could not wait for engine: {error}"));
        }
    };

    if let Err(error) = join_pumps(stdout_task, stderr_task).await {
        emit_status(app.as_ref(), run_id, "error", error.clone(), None);
        return Err(error);
    }

    let (stdout, stdout_truncated) = stdout_buffer.render();
    let (stderr, stderr_truncated) = stderr_buffer.render();
    let code = status.code();
    emit_status(
        app.as_ref(),
        run_id,
        "finished",
        format!("Engine exited with code {code:?}"),
        code,
    );
    Ok(RunOutputDto {
        exit_code: code,
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
    })
}

async fn cancel_engine_run(run_id: &str) -> Result<(), String> {
    let run = engine_runs()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(run_id)
        .cloned();
    let Some(run) = run else {
        return Err("engine run is not running".to_string());
    };

    run.cancelled.store(true, Ordering::SeqCst);
    let child = run.child.lock().await.take();
    if let Some(mut child) = child {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
    engine_runs()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .remove(run_id);
    Ok(())
}

#[tauri::command]
pub async fn cancel_engine_run_command(run_id: String) -> Result<(), String> {
    cancel_engine_run(&run_id).await
}

async fn run_engine_command(
    engine: &str,
    args: Vec<String>,
    llm: &LlmSettings,
    token: Option<&str>,
    stream: Option<(&AppHandle<tauri::Wry>, &str)>,
) -> Result<RunOutputDto, String> {
    let engine = resolve_engine(engine)?;
    if is_interpreter_engine(&engine) && !interpreter_allowed() {
        return Err(format!(
            "engine '{engine}' is a shell or interpreter; Apsis launches one executable directly. \
             Point Engine at the apsis executable itself (for example a virtualenv's Scripts/apsis.exe), \
             or set APSIS_ENGINE_ALLOW_INTERPRETER=1 if you really need an interpreter wrapper."
        ));
    }

    let mut command = tokio::process::Command::new(&engine);
    #[cfg(windows)]
    // Issue #63: the engine is a console-subsystem executable. Without
    // CREATE_NO_WINDOW, Windows allocates a fresh console for it, so GUI
    // users see a stray black window (empty because output is piped).
    command.creation_flags(0x08000000);
    apply_env_allowlist(&mut command);
    command.args(args);
    if let Some(token) = token {
        command.env("GITHUB_TOKEN", token);
    }
    command
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    apply_llm_env(&mut command, llm);

    let limits = EngineLimits::from_env();
    match stream {
        Some((app, run_id)) => run_engine_stream(command, Some(app.clone()), run_id, limits).await,
        None => {
            static NON_STREAM_RUNS: AtomicU64 = AtomicU64::new(0);
            let run_id = format!(
                "non-stream-{}-{}",
                std::process::id(),
                NON_STREAM_RUNS.fetch_add(1, Ordering::Relaxed)
            );
            run_engine_stream::<tauri::Wry>(command, None, &run_id, limits).await
        }
    }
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
    fn child_environment_drops_ambient_secrets_and_keeps_essentials() {
        let ambient = vec![
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("HOME".to_string(), "/home/dev".to_string()),
            (
                "AWS_SECRET_ACCESS_KEY***".to_string(),
                "aws-ambient-value".to_string(),
            ),
            ("OPENAI_API_KEY".to_string(), "sk-ambien…here".to_string()),
            ("LANG".to_string(), "en_US.UTF-8".to_string()),
        ];
        let selected = select_allowlisted_env(&ambient, false);
        let keys: Vec<&str> = selected.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec!["PATH", "HOME", "LANG"]);
    }

    #[test]
    fn windows_environment_matching_is_case_insensitive() {
        let ambient = vec![
            ("SystemRoot".to_string(), "C:\\Windows".to_string()),
            ("userprofile".to_string(), "C:\\Users\\dev".to_string()),
            ("GITHUB_TOKEN".to_string(), "ghp_ambient".to_string()),
        ];
        let selected = select_allowlisted_env(&ambient, true);
        let keys: Vec<&str> = selected.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, vec!["SystemRoot", "userprofile"]);
    }

    #[test]
    fn interpreter_engines_are_refused_but_named_executables_pass() {
        assert!(is_interpreter_engine("/bin/sh"));
        assert!(is_interpreter_engine("python3"));
        assert!(is_interpreter_engine(
            "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
        ));
        assert!(!is_interpreter_engine("/home/dev/.local/bin/apsis"));
        assert!(!is_interpreter_engine(
            "C:\\Users\\dev\\.venv\\Scripts\\apsis.exe"
        ));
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

    #[test]
    fn repo_config_args_wire_repo_and_ref() {
        // Issue #64: the viewer fetches the repo's merged config from GitHub.
        assert_eq!(
            repo_config_args(&[], "itsflownium/orbit", "main"),
            ["config", "--repo", "itsflownium/orbit", "--ref", "main"]
        );
        // Extra engine args are preserved ahead of the subcommand.
        assert_eq!(
            repo_config_args(&["--json".to_string()], "o/r", "dev"),
            ["--json", "config", "--repo", "o/r", "--ref", "dev"]
        );
    }

    #[test]
    fn pins_args_puts_workspace_before_subcommand() {
        // `--workspace` is a global flag, so it must precede `pins`.
        assert_eq!(
            pins_args(&[], Some("/tmp/ws")),
            ["--workspace", "/tmp/ws", "pins"]
        );
        // No workspace → just `pins`.
        assert_eq!(pins_args(&[], None), ["pins"]);
        // Blank workspace is ignored.
        assert_eq!(pins_args(&[], Some("   ")), ["pins"]);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn run_engine_passes_token_and_captures_output() {
        // The launcher guard (#36) refuses shells by default; this test
        // is about token redaction / LLM env, so opt in explicitly.
        std::env::set_var("APSIS_ENGINE_ALLOW_INTERPRETER", "1");
        let out = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "cmd".into(),
                engine_args: vec![
                    "/c".into(),
                    "echo".into(),
                    "GITHUB_TOKEN=%GITHUB_TOKEN%".into(),
                ],
                llm: empty_llm(),
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(
            !out.stdout.contains("test-token"),
            "token leaked: {}",
            out.stdout
        );
        assert!(out.stdout.contains("***"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_passes_token_and_captures_output() {
        // The launcher guard (#36) refuses shells by default; this test
        // is about token redaction / LLM env, so opt in explicitly.
        std::env::set_var("APSIS_ENGINE_ALLOW_INTERPRETER", "1");
        let out = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "sh".into(),
                engine_args: vec![
                    "-c".into(),
                    "printf 'GITHUB_TOKEN=%s\\n' \"$GITHUB_TOKEN\"".into(),
                ],
                llm: empty_llm(),
            },
            "test-token",
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(
            !out.stdout.contains("test-token"),
            "token leaked: {}",
            out.stdout
        );
        assert!(out.stdout.contains("***"));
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

    #[tokio::test]
    async fn run_engine_stream_collects_output() {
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
        let out = run_engine_stream::<tauri::Wry>(
            command,
            None,
            "test-run-collect",
            EngineLimits {
                stdout_limit: 20_000,
                stderr_limit: 20_000,
                timeout: Duration::from_secs(10),
            },
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("out-line"), "stdout: {}", out.stdout);
        assert!(out.stderr.contains("err-line"), "stderr: {}", out.stderr);
        assert!(!out.stdout_truncated);
        assert!(!out.stderr_truncated);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_passes_llm_settings_unix() {
        // The launcher guard (#36) refuses shells by default; this test
        // is about token redaction / LLM env, so opt in explicitly.
        std::env::set_var("APSIS_ENGINE_ALLOW_INTERPRETER", "1");
        let result = run_engine(
            DryRunArgs {
                repo: "o/r".into(),
                number: 2,
                workspace: None,
                engine: "sh".into(),
                engine_args: vec![
                    "-c".into(),
                    "printf '%s:%s:%s' \"$APSIS_LLM_BASE_URL\" \"$APSIS_LLM_REVIEW_MODEL\" \"$APSIS_LLM_TEMPERATURE\"".into(),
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
        .await;
        let out = result.unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(
            out.stdout.trim(),
            "http://localhost:8000/v1:test-review-model:0.2",
            "stdout was {:?}",
            out.stdout
        );
    }

    #[test]
    fn capture_buffer_keeps_head_tail_and_counts_omitted_bytes() {
        let buffer = CaptureBuffer::new(1_000);
        buffer.push(&[b'a'; 10_000]);
        buffer.push(&[b'b'; 10_000]);
        let (text, truncated) = buffer.render();
        assert!(truncated);
        assert!(
            text.starts_with('a'),
            "head missing: {}",
            &text[..text.len().min(80)]
        );
        assert!(text.contains('b'), "tail missing");
        assert!(text.contains("bytes omitted"));
        assert!(
            text.len() < 2_000,
            "buffer exceeded its limit: {}",
            text.len()
        );
    }

    #[test]
    fn redact_text_masks_tokens_and_bearer_credentials() {
        let input = "GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz\n";
        let output = redact_text(input);
        assert!(!output.contains("ghp_abcdefghijklmnopqrstuvwxyz"));
        assert!(!output.contains("abcdefghijklmnopqrstuvwxy"));
        assert_eq!(output.matches("***").count(), 2);
    }

    #[tokio::test]
    async fn run_engine_stream_caps_output_and_keeps_head_tail() {
        let script = if cfg!(windows) {
            "0..2999 | ForEach-Object { \"out-$_\" }; 0..2999 | ForEach-Object { [Console]::Error.WriteLine(\"err-$_\") }"
        } else {
            "seq 0 2999 | sed 's/^/out-/'; seq 0 2999 | sed 's/^/err-/' >&2"
        };
        let mut command = if cfg!(windows) {
            let mut command = tokio::process::Command::new("powershell");
            command.args(["-NoProfile", "-Command", script]);
            command
        } else {
            let mut command = tokio::process::Command::new("sh");
            command.args(["-c", script]);
            command
        };
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());
        let out = run_engine_stream::<tauri::Wry>(
            command,
            None,
            "test-run-bounds",
            EngineLimits {
                stdout_limit: 4_096,
                stderr_limit: 4_096,
                timeout: Duration::from_secs(10),
            },
        )
        .await
        .unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout_truncated);
        assert!(out.stderr_truncated);
        assert!(
            out.stdout.starts_with("out-0"),
            "stdout head missing: {:?}",
            &out.stdout[..out.stdout.len().min(200)]
        );
        assert!(
            out.stdout.contains("out-2999"),
            "stdout tail missing: len={} count={} tail={:?}",
            out.stdout.len(),
            out.stdout.matches("out-").count(),
            &out.stdout[out.stdout.len().saturating_sub(200)..]
        );
        assert!(
            out.stderr.contains("err-2999"),
            "stderr tail missing: len={} count={} tail={:?}",
            out.stderr.len(),
            out.stderr.matches("err-").count(),
            &out.stderr[out.stderr.len().saturating_sub(200)..]
        );
        assert!(
            out.stdout.len() < 8_192,
            "stdout buffer too large: {}",
            out.stdout.len()
        );
        assert!(
            out.stderr.len() < 8_192,
            "stderr buffer too large: {}",
            out.stderr.len()
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_stream_redacts_secrets() {
        let mut command = tokio::process::Command::new("sh");
        command.args([
            "-c",
            "printf 'GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz\\nAuthorization: Bearer abcdefghijklmnopqrstuvwxyz\\n'",
        ]);
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());
        let out = run_engine_stream::<tauri::Wry>(
            command,
            None,
            "test-run-redact",
            EngineLimits {
                stdout_limit: 20_000,
                stderr_limit: 20_000,
                timeout: Duration::from_secs(10),
            },
        )
        .await
        .unwrap();
        assert!(!out.stdout.contains("ghp_abcdefghijklmnopqrstuvwxyz"));
        assert!(!out.stdout.contains("abcdefghijklmnopqrstuvwxyz"));
        assert!(out.stdout.contains("***"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_stream_timeout_kills_child() {
        let marker = std::env::temp_dir().join(format!(
            "apsis-timeout-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = std::fs::remove_file(&marker);
        let mut command = tokio::process::Command::new("sh");
        command.args(["-c", "echo $$ > \"$1\"; exec sleep 60", "sh"]);
        command.arg(&marker);
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());
        let started = std::time::Instant::now();
        let result = run_engine_stream::<tauri::Wry>(
            command,
            None,
            "test-run-timeout",
            EngineLimits {
                stdout_limit: 1_024,
                stderr_limit: 1_024,
                timeout: Duration::from_secs(1),
            },
        )
        .await;
        assert!(result.is_err(), "expected timeout");
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok());
        if let Some(pid) = pid {
            let status = std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status();
            assert!(
                status.map(|status| !status.success()).unwrap_or(true),
                "child still running"
            );
        }
        let _ = std::fs::remove_file(&marker);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_engine_stream_cancellation_kills_child() {
        let marker = std::env::temp_dir().join(format!(
            "apsis-cancel-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = std::fs::remove_file(&marker);
        let mut command = tokio::process::Command::new("sh");
        command.args(["-c", "echo $$ > \"$1\"; exec sleep 60", "sh"]);
        command.arg(&marker);
        command.stdout(std::process::Stdio::piped());
        command.stderr(std::process::Stdio::piped());

        let run_id = "test-run-cancel".to_string();
        let cancel_id = run_id.clone();
        let canceller = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            cancel_engine_run(&cancel_id).await
        });
        let result = run_engine_stream::<tauri::Wry>(
            command,
            None,
            &run_id,
            EngineLimits {
                stdout_limit: 1_024,
                stderr_limit: 1_024,
                timeout: Duration::from_secs(10),
            },
        )
        .await;
        assert!(result.is_err(), "expected cancellation");
        match result {
            Err(error) => assert!(error.contains("cancelled")),
            Ok(_) => panic!("expected cancellation"),
        }
        let canceller = tokio::time::timeout(Duration::from_secs(2), canceller)
            .await
            .expect("canceller hung")
            .expect("cancellation failed");
        assert!(canceller.is_ok());
        let pid = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok());
        if let Some(pid) = pid {
            let status = std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status();
            assert!(
                status.map(|status| !status.success()).unwrap_or(true),
                "child still running"
            );
        }
        let _ = std::fs::remove_file(&marker);
    }
}

#[test]
fn capture_buffer_many_small_chunks_keeps_tail() {
    let buffer = CaptureBuffer::new(4_096);
    for index in 0..3_000 {
        buffer.push(format!("out-{index}\n").as_bytes());
    }
    let (text, truncated) = buffer.render();
    assert!(truncated);
    assert!(
        text.contains("out-2999"),
        "tail missing: {}",
        &text[text.len().saturating_sub(200)..]
    );
    assert!(text.len() < 8_192);
}
