//! GitHub read access for the console.
//!
//! Everything here is read-only: repository/PR metadata and check runs. The engine
//! (Apsis) remains the only component that writes to GitHub. Tokens are read from the
//! OS keyring by the Tauri commands; this module never sees a token in a URL or argv.

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::auth;

const API: &str = "https://api.github.com";

// --------------------------------------------------------------------------- DTOs

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    pub login: String,
    pub avatar_url: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RepoDto {
    pub name_with_owner: String,
    pub name: String,
    pub private: bool,
    pub stars: u32,
    pub updated_at: String,
    pub default_branch: String,
    pub description: Option<String>,
}

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Success,
    Failure,
    Pending,
    Expected,
    Neutral,
    Skipped,
    Unknown,
}

impl CheckState {
    pub fn from_graphql(value: &str) -> Self {
        match value {
            "SUCCESS" => Self::Success,
            "FAILURE" | "TIMED_OUT" | "ACTION_REQUIRED" | "ERROR" => Self::Failure,
            "PENDING" | "QUEUED" | "WAITING" | "REQUESTED" | "STOPPED" => Self::Pending,
            "EXPECTED" => Self::Expected,
            "NEUTRAL" | "SKIPPED" => Self::Skipped,
            _ => Self::Unknown,
        }
    }

    pub fn from_conclusion(value: Option<&str>) -> Self {
        match value.unwrap_or("") {
            "success" => Self::Success,
            "failure" | "timed_out" | "action_required" | "cancelled" => Self::Failure,
            "neutral" => Self::Neutral,
            "skipped" | "stale" => Self::Skipped,
            "" | "pending" => Self::Pending,
            _ => Self::Unknown,
        }
    }

    pub fn from_status(value: Option<&str>) -> Self {
        match value.unwrap_or("") {
            "success" => Self::Success,
            "failure" | "error" | "critical" | "timed_out" | "action_required" => Self::Failure,
            "pending" | "queued" | "in_progress" => Self::Pending,
            "neutral" => Self::Neutral,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Success => "passing",
            Self::Failure => "failing",
            Self::Pending => "pending",
            Self::Expected => "expected",
            Self::Neutral => "neutral",
            Self::Skipped => "skipped",
            Self::Unknown => "unknown",
        }
    }
}

impl std::fmt::Display for CheckState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct LabelDto {
    pub name: String,
    pub color: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PrDto {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub draft: bool,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub mergeable: Option<bool>,
    pub labels: Vec<LabelDto>,
    pub checks: CheckState,
    pub updated_at: String,
    pub url: String,
    pub head_ref: String,
    pub base_ref: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CheckRunDto {
    pub name: String,
    pub kind: &'static str, // "check" or "status"
    pub state: CheckState,
    pub url: Option<String>,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct CheckSummaryDto {
    pub state: CheckState,
    pub total: u32,
    pub succeeded: u32,
    pub failed: u32,
    pub pending: u32,
    /// Where the counts came from, so the UI can be honest about a partial read.
    pub source: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PrDetailDto {
    pub number: u64,
    pub title: String,
    pub body: Option<String>,
    pub author: String,
    pub draft: bool,
    pub mergeable: Option<bool>,
    pub mergeable_state: Option<String>,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub url: String,
    pub created_at: String,
    pub updated_at: String,
    pub labels: Vec<LabelDto>,
    pub head_ref: String,
    pub base_ref: String,
    pub head_sha: String,
    pub checks: CheckSummaryDto,
    pub check_runs: Vec<CheckRunDto>,
}

// --------------------------------------------------------------------------- keyring (thin wrappers)

pub fn has_token() -> Result<bool, String> {
    auth::has_token()
}

pub fn save_token(token: &str) -> Result<(), String> {
    auth::save_token(token)
}

pub fn clear_token() -> Result<(), String> {
    auth::clear_token()
}

// --------------------------------------------------------------------------- HTTP client

pub struct Api {
    client: reqwest::Client,
    token: String,
}

impl Api {
    pub fn from_token(token: String) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("apsis-console")
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("build HTTP client");
        Self { client, token }
    }

    pub fn from_keyring() -> Result<Self, String> {
        let token = auth::entry("github")?
            .get_password()
            .map_err(|e| format!("not signed in ({e})"))?;
        if token.is_empty() {
            return Err("not signed in".into());
        }
        Ok(Self::from_token(token))
    }

    fn url(&self, path: &str) -> String {
        format!("{API}{path}")
    }

    async fn graphql_response(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<reqwest::Response, String> {
        let mut last_error = None;
        for attempt in 0..3 {
            let result = self
                .client
                .post(format!("{API}/graphql"))
                .bearer_auth(&self.token)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .json(&serde_json::json!({ "query": query, "variables": variables }))
                .send()
                .await;

            match result {
                Ok(response) => {
                    let status = response.status();
                    if status.is_success() {
                        return Ok(response);
                    }
                    let text = response.text().await.unwrap_or_default();
                    let error = public_error(status.as_u16(), &text);
                    if is_retryable_status(status.as_u16()) && attempt + 1 < 3 {
                        last_error = Some(error);
                        tokio::time::sleep(std::time::Duration::from_millis(
                            250 * (attempt + 1) as u64,
                        ))
                        .await;
                        continue;
                    }
                    return Err(error);
                }
                Err(err) => {
                    last_error = Some(format!("network error: {err}"));
                    if attempt + 1 < 3 {
                        tokio::time::sleep(std::time::Duration::from_millis(
                            250 * (attempt + 1) as u64,
                        ))
                        .await;
                        continue;
                    }
                    return Err(last_error.unwrap());
                }
            }
        }
        Err(last_error.unwrap_or_else(|| "network error".to_string()))
    }

    async fn rest_response(&self, path: &str) -> Result<reqwest::Response, String> {
        let mut last_error = None;
        for attempt in 0..3 {
            let result = self
                .client
                .get(self.url(path))
                .bearer_auth(&self.token)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .send()
                .await;

            match result {
                Ok(response) => {
                    let status = response.status();
                    if status.is_success() {
                        return Ok(response);
                    }
                    let text = response.text().await.unwrap_or_default();
                    let error = public_error(status.as_u16(), &text);
                    if is_retryable_status(status.as_u16()) && attempt + 1 < 3 {
                        last_error = Some(error);
                        tokio::time::sleep(std::time::Duration::from_millis(
                            250 * (attempt + 1) as u64,
                        ))
                        .await;
                        continue;
                    }
                    return Err(error);
                }
                Err(err) => {
                    last_error = Some(format!("network error: {err}"));
                    if attempt + 1 < 3 {
                        tokio::time::sleep(std::time::Duration::from_millis(
                            250 * (attempt + 1) as u64,
                        ))
                        .await;
                        continue;
                    }
                    return Err(last_error.unwrap());
                }
            }
        }
        Err(last_error.unwrap_or_else(|| "network error".to_string()))
    }

    async fn gql<T: DeserializeOwned + Send + 'static>(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<T, String> {
        let response = self.graphql_response(query, variables).await?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(public_error(status.as_u16(), &text));
        }

        #[derive(Deserialize)]
        struct Envelope<T> {
            data: Option<T>,
            errors: Option<Vec<GqlError>>,
        }
        #[derive(Deserialize)]
        struct GqlError {
            message: String,
        }

        let body = response
            .text()
            .await
            .map_err(|e| format!("could not read GitHub response: {e}"))?;
        let envelope: Envelope<T> = serde_json::from_str(&body).map_err(|e| {
            format!(
                "could not read GitHub response ({e}): {}",
                body.chars().take(2000).collect::<String>()
            )
        })?;

        if let Some(errors) = envelope.errors {
            if let Some(first) = errors.into_iter().next() {
                return Err(first.message);
            }
        }
        envelope
            .data
            .ok_or_else(|| "GitHub returned no data".to_string())
    }

    async fn rest<T: DeserializeOwned + Send + 'static>(&self, path: &str) -> Result<T, String> {
        let response = self.rest_response(path).await?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(public_error(status.as_u16(), &text));
        }

        let body = response
            .text()
            .await
            .map_err(|e| format!("could not read GitHub response: {e}"))?;
        serde_json::from_str(&body).map_err(|e| {
            format!(
                "could not read GitHub response ({e}): {}",
                body.chars().take(400).collect::<String>()
            )
        })
    }

    pub async fn whoami(&self) -> Result<AccountDto, String> {
        #[derive(Deserialize)]
        struct User {
            login: String,
            avatar_url: String,
        }
        let user: User = self.rest("/user").await?;
        Ok(AccountDto {
            login: user.login,
            avatar_url: user.avatar_url,
        })
    }

    /// Read-only scopes the credential was granted, taken from GitHub's
    /// `X-OAuth-Scopes` response header. A GitHub App installation token has no
    /// OAuth scopes, so an empty list simply means "scopes do not apply" rather
    /// than being an error — a 401 must never be masked as "no scopes", because
    /// that is exactly the revoked-token case the UI has to surface.
    pub async fn token_scopes(&self) -> Result<Vec<String>, String> {
        let response = self
            .client
            .get(self.url("/user"))
            .bearer_auth(&self.token)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
            .map_err(|e| format!("network error: {e}"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(public_error(status.as_u16(), ""));
        }
        let scopes = response
            .headers()
            .get("x-oauth-scopes")
            .and_then(|header| header.to_str().ok())
            .map(|scopes_str| {
                scopes_str
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        Ok(scopes)
    }

    /// The repositories this credential can actually read, as `owner/name`.
    /// Surfaces "what did the App install grant me" without inventing a second
    /// query path, so the App and PAT modes report identically.
    pub async fn reachable_repositories(&self) -> Result<Vec<String>, String> {
        let repos = self.list_repos(100).await?;
        Ok(repos.into_iter().map(|r| r.name_with_owner).collect())
    }

    pub async fn list_repos(&self, first: u32) -> Result<Vec<RepoDto>, String> {
        #[derive(Deserialize)]
        struct Response {
            viewer: Viewer,
        }
        #[derive(Deserialize)]
        struct Viewer {
            repositories: Repos,
        }
        #[derive(Deserialize)]
        struct Repos {
            nodes: Vec<RepoNode>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RepoNode {
            name_with_owner: String,
            name: String,
            is_private: bool,
            stargazer_count: u32,
            updated_at: String,
            default_branch_ref: Option<BranchRef>,
            description: Option<String>,
        }
        #[derive(Deserialize)]
        struct BranchRef {
            name: String,
        }

        let query = r#"
            query ViewerRepos($first: Int!) {
              viewer {
                repositories(first: $first, orderBy: {field: PUSHED_AT, direction: DESC}) {
                  nodes {
                    nameWithOwner
                    name
                    isPrivate
                    stargazerCount
                    updatedAt
                    defaultBranchRef { name }
                    description
                  }
                }
              }
            }
        "#;

        let response: Response = self
            .gql(query, serde_json::json!({ "first": first }))
            .await?;

        Ok(response
            .viewer
            .repositories
            .nodes
            .into_iter()
            .map(|node| RepoDto {
                default_branch: node
                    .default_branch_ref
                    .map(|b| b.name)
                    .unwrap_or_else(|| "main".into()),
                name_with_owner: node.name_with_owner,
                name: node.name,
                private: node.is_private,
                stars: node.stargazer_count,
                updated_at: node.updated_at,
                description: node.description,
            })
            .collect())
    }

    pub async fn list_prs(
        &self,
        owner: &str,
        name: &str,
        first: u32,
    ) -> Result<Vec<PrDto>, String> {
        #[derive(Deserialize)]
        struct Response {
            repository: Repo,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Repo {
            pull_requests: Prs,
        }
        #[derive(Deserialize)]
        struct Prs {
            nodes: Vec<PrNode>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct PrNode {
            number: u64,
            title: String,
            is_draft: bool,
            mergeable: Option<String>,
            additions: u64,
            deletions: u64,
            changed_files: u64,
            url: String,
            updated_at: String,
            author: Option<Author>,
            labels: Option<Labels>,
            head_ref: Ref,
            base_ref: Ref,
            commits: Commits,
        }
        #[derive(Deserialize)]
        struct Author {
            login: String,
        }
        #[derive(Deserialize)]
        struct Labels {
            nodes: Vec<Label>,
        }
        #[derive(Deserialize)]
        struct Label {
            name: String,
            color: String,
        }
        #[derive(Deserialize)]
        struct Ref {
            name: String,
        }
        #[derive(Deserialize)]
        struct Commits {
            nodes: Vec<CommitNode>,
        }
        #[derive(Deserialize)]
        struct CommitNode {
            commit: Commit,
        }
        #[derive(Deserialize)]
        struct Commit {
            status_check_rollup: Option<Rollup>,
        }
        #[derive(Deserialize)]
        struct Rollup {
            state: Option<String>,
        }

        let query = r#"
            query RepoPullRequests($owner: String!, $name: String!, $first: Int!) {
              repository(owner: $owner, name: $name) {
                pullRequests(first: $first, states: [OPEN], orderBy: {field: UPDATED_AT, direction: DESC}) {
                  nodes {
                    number
                    title
                    isDraft
                    mergeable
                    additions
                    deletions
                    changedFiles
                    url
                    updatedAt
                    author { login }
                    labels(first: 100) { nodes { name color } }
                    headRef { name }
                    baseRef { name }
                    commits(last: 1) {
                      nodes {
                        commit {
                          statusCheckRollup { state }
                        }
                      }
                    }
                  }
                }
              }
            }
        "#;

        let response: Response = self
            .gql(
                query,
                serde_json::json!({
                    "owner": owner,
                    "name": name,
                    "first": first,
                }),
            )
            .await?;

        Ok(response
            .repository
            .pull_requests
            .nodes
            .into_iter()
            .map(|pr| PrDto {
                number: pr.number,
                title: pr.title,
                author: pr
                    .author
                    .map(|a| a.login)
                    .unwrap_or_else(|| "unknown".into()),
                draft: pr.is_draft,
                additions: pr.additions,
                deletions: pr.deletions,
                changed_files: pr.changed_files,
                mergeable: mergeable_flag(pr.mergeable.as_deref()),
                labels: pr
                    .labels
                    .map(|labels| {
                        labels
                            .nodes
                            .into_iter()
                            .map(|label| LabelDto {
                                name: label.name,
                                color: label.color,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                checks: pr
                    .commits
                    .nodes
                    .first()
                    .and_then(|c| c.commit.status_check_rollup.as_ref())
                    .and_then(|r| r.state.as_deref())
                    .map(CheckState::from_graphql)
                    .unwrap_or(CheckState::Unknown),
                updated_at: pr.updated_at,
                url: pr.url,
                head_ref: pr.head_ref.name,
                base_ref: pr.base_ref.name,
            })
            .collect())
    }

    pub async fn get_pr(
        &self,
        owner: &str,
        name: &str,
        number: u64,
    ) -> Result<PrDetailDto, String> {
        match self.get_pr_graphql(owner, name, number).await {
            Ok(pr) => Ok(pr),
            // GitHub has intermittently returned 500 for the detail query while
            // the REST endpoint works. Retry above already handled transient
            // failures; fall back once if the detail query is still failing.
            Err(err) if is_server_error(&err) => self.get_pr_rest(owner, name, number).await,
            Err(err) => Err(err),
        }
    }

    async fn get_pr_graphql(
        &self,
        owner: &str,
        name: &str,
        number: u64,
    ) -> Result<PrDetailDto, String> {
        #[derive(Deserialize)]
        struct Response {
            repository: Repo,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Repo {
            pull_request: Option<Pr>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Pr {
            title: String,
            body: Option<String>,
            is_draft: bool,
            mergeable: Option<String>,
            additions: u64,
            deletions: u64,
            changed_files: u64,
            url: String,
            created_at: String,
            updated_at: String,
            author: Option<Author>,
            labels: Option<Labels>,
            head_ref: RefFull,
            base_ref: Ref,
            commits: Commits,
        }
        #[derive(Deserialize)]
        struct RefFull {
            name: String,
        }
        #[derive(Deserialize)]
        struct Author {
            login: String,
        }
        #[derive(Deserialize)]
        struct Labels {
            nodes: Vec<Label>,
        }
        #[derive(Deserialize)]
        struct Label {
            name: String,
            color: String,
        }
        #[derive(Deserialize)]
        struct Ref {
            name: String,
        }
        #[derive(Deserialize)]
        struct Commits {
            nodes: Vec<CommitNode>,
        }
        #[derive(Deserialize)]
        struct CommitNode {
            commit: Commit,
        }
        #[derive(Deserialize)]
        struct Commit {
            oid: Option<String>,
            status_check_rollup: Option<Rollup>,
        }
        #[derive(Deserialize)]
        struct Rollup {
            state: Option<String>,
        }

        let query = r#"
            query PullRequestDetail($owner: String!, $name: String!, $number: Int!) {
              repository(owner: $owner, name: $name) {
                pullRequest(number: $number) {
                  title
                  body
                  isDraft
                  mergeable
                  additions
                  deletions
                  changedFiles
                  url
                  createdAt
                  updatedAt
                  author { login }
                  labels(first: 100) { nodes { name color } }
                  headRef { name }
                  baseRef { name }
                  commits(last: 1) {
                    nodes {
                      commit {
                        oid
                        statusCheckRollup { state }
                      }
                    }
                  }
                }
              }
            }
        "#;

        let response: Response = self
            .gql(
                query,
                serde_json::json!({
                    "owner": owner,
                    "name": name,
                    "number": number,
                }),
            )
            .await?;

        let pr = response
            .repository
            .pull_request
            .ok_or_else(|| "pull request not found".to_string())?;

        let head_sha = pr
            .commits
            .nodes
            .first()
            .and_then(|c| c.commit.oid.clone())
            .unwrap_or_default();
        let rollup_state = pr
            .commits
            .nodes
            .first()
            .and_then(|c| c.commit.status_check_rollup.as_ref())
            .and_then(|r| r.state.as_deref())
            .map(CheckState::from_graphql)
            .unwrap_or(CheckState::Unknown);

        let mut runs: Vec<CheckRunDto> = Vec::new();
        let mut saw_check_runs = false;
        let mut saw_statuses = false;

        if !head_sha.is_empty() {
            if let Ok(check_runs) = self.check_runs(owner, name, &head_sha).await {
                if !check_runs.is_empty() {
                    saw_check_runs = true;
                    runs.extend(check_runs);
                }
            }
            if let Ok(statuses) = self.commit_status(owner, name, &head_sha).await {
                if !statuses.is_empty() {
                    saw_statuses = true;
                    runs.extend(statuses);
                }
            }
        }

        let checks = if runs.is_empty() {
            CheckSummaryDto {
                state: rollup_state,
                total: 0,
                succeeded: 0,
                failed: 0,
                pending: 0,
                source: "rollup".into(),
            }
        } else {
            let source = match (saw_check_runs, saw_statuses) {
                (true, true) => "check-runs + commit-status",
                (true, false) => "check-runs",
                (false, true) => "commit-status",
                (false, false) => "unavailable",
            };
            summarize(&runs, rollup_state, source)
        };

        Ok(PrDetailDto {
            number,
            title: pr.title,
            body: pr.body,
            author: pr
                .author
                .map(|a| a.login)
                .unwrap_or_else(|| "unknown".into()),
            draft: pr.is_draft,
            mergeable: mergeable_flag(pr.mergeable.as_deref()),
            mergeable_state: None,
            additions: pr.additions,
            deletions: pr.deletions,
            changed_files: pr.changed_files,
            url: pr.url,
            created_at: pr.created_at,
            updated_at: pr.updated_at,
            labels: pr
                .labels
                .map(|labels| {
                    labels
                        .nodes
                        .into_iter()
                        .map(|label| LabelDto {
                            name: label.name,
                            color: label.color,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            head_ref: pr.head_ref.name,
            base_ref: pr.base_ref.name,
            head_sha,
            checks,
            check_runs: runs,
        })
    }

    async fn get_pr_rest(
        &self,
        owner: &str,
        name: &str,
        number: u64,
    ) -> Result<PrDetailDto, String> {
        #[derive(Deserialize)]
        struct Pull {
            title: String,
            body: Option<String>,
            draft: bool,
            mergeable: Option<bool>,
            mergeable_state: Option<String>,
            additions: u64,
            deletions: u64,
            changed_files: u64,
            html_url: String,
            created_at: String,
            updated_at: String,
            user: User,
            labels: Vec<Label>,
            head: Head,
            base: Ref,
        }

        #[derive(Deserialize)]
        struct User {
            login: String,
        }

        #[derive(Deserialize)]
        struct Label {
            name: String,
            color: String,
        }

        #[derive(Deserialize)]
        struct Ref {
            r#ref: String,
        }

        #[derive(Deserialize)]
        struct Head {
            r#ref: String,
            sha: String,
        }

        let pr: Pull = self
            .rest(&format!(
                "/repos/{}/pulls/{number}",
                owner_repo(owner, name)
            ))
            .await?;

        let mut runs: Vec<CheckRunDto> = Vec::new();
        let mut saw_check_runs = false;
        let mut saw_statuses = false;

        if !pr.head.sha.is_empty() {
            if let Ok(check_runs) = self.check_runs(owner, name, &pr.head.sha).await {
                if !check_runs.is_empty() {
                    saw_check_runs = true;
                    runs.extend(check_runs);
                }
            }
            if let Ok(statuses) = self.commit_status(owner, name, &pr.head.sha).await {
                if !statuses.is_empty() {
                    saw_statuses = true;
                    runs.extend(statuses);
                }
            }
        }

        let checks = if runs.is_empty() {
            CheckSummaryDto {
                state: CheckState::Unknown,
                total: 0,
                succeeded: 0,
                failed: 0,
                pending: 0,
                source: "unavailable".into(),
            }
        } else {
            let source = match (saw_check_runs, saw_statuses) {
                (true, true) => "check-runs + commit-status",
                (true, false) => "check-runs",
                (false, true) => "commit-status",
                (false, false) => "unavailable",
            };
            summarize(&runs, CheckState::Unknown, source)
        };

        Ok(PrDetailDto {
            number,
            title: pr.title,
            body: pr.body,
            author: pr.user.login,
            draft: pr.draft,
            mergeable: pr.mergeable,
            mergeable_state: pr.mergeable_state,
            additions: pr.additions,
            deletions: pr.deletions,
            changed_files: pr.changed_files,
            url: pr.html_url,
            created_at: pr.created_at,
            updated_at: pr.updated_at,
            labels: pr
                .labels
                .into_iter()
                .map(|label| LabelDto {
                    name: label.name,
                    color: label.color,
                })
                .collect(),
            head_ref: pr.head.r#ref,
            base_ref: pr.base.r#ref,
            head_sha: pr.head.sha,
            checks,
            check_runs: runs,
        })
    }

    async fn check_runs(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<Vec<CheckRunDto>, String> {
        #[derive(Deserialize)]
        struct Response {
            check_runs: Vec<CheckRunJson>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct CheckRunJson {
            name: String,
            conclusion: Option<String>,
            html_url: Option<String>,
        }

        let response: Response = self
            .rest(&format!(
                "/repos/{}/commits/{sha}/check-runs?per_page=100",
                owner_repo(owner, repo)
            ))
            .await?;

        Ok(response
            .check_runs
            .into_iter()
            .map(|run| CheckRunDto {
                name: run.name,
                kind: "check",
                state: CheckState::from_conclusion(run.conclusion.as_deref()),
                url: run.html_url,
            })
            .collect())
    }

    async fn commit_status(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
    ) -> Result<Vec<CheckRunDto>, String> {
        #[derive(Deserialize)]
        struct Response {
            statuses: Vec<StatusJson>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct StatusJson {
            context: String,
            state: String,
            target_url: Option<String>,
        }

        let response: Response = self
            .rest(&format!(
                "/repos/{}/commits/{sha}/status",
                owner_repo(owner, repo)
            ))
            .await?;

        Ok(response
            .statuses
            .into_iter()
            .map(|status| CheckRunDto {
                name: status.context,
                kind: "status",
                state: CheckState::from_status(Some(&status.state)),
                url: status.target_url,
            })
            .collect())
    }
}

fn is_retryable_status(status: u16) -> bool {
    matches!(status, 500 | 502 | 503 | 504)
}

fn is_server_error(message: &str) -> bool {
    message.starts_with("GitHub API 5")
}

fn owner_repo(owner: &str, repo: &str) -> String {
    format!("{owner}/{repo}")
}

fn mergeable_flag(value: Option<&str>) -> Option<bool> {
    match value {
        Some("MERGEABLE") => Some(true),
        Some("CONFLICTING") => Some(false),
        _ => None,
    }
}

fn summarize(runs: &[CheckRunDto], fallback: CheckState, source: &str) -> CheckSummaryDto {
    let total = runs.len() as u32;
    let succeeded = runs
        .iter()
        .filter(|r| r.state == CheckState::Success)
        .count() as u32;
    let failed = runs
        .iter()
        .filter(|r| r.state == CheckState::Failure)
        .count() as u32;
    let pending = runs
        .iter()
        .filter(|r| matches!(r.state, CheckState::Pending | CheckState::Expected))
        .count() as u32;

    let state = if failed > 0 {
        CheckState::Failure
    } else if pending > 0 {
        CheckState::Pending
    } else if total > 0 && succeeded == total {
        CheckState::Success
    } else if total == 0 {
        fallback
    } else {
        CheckState::Unknown
    };

    CheckSummaryDto {
        state,
        total,
        succeeded,
        failed,
        pending,
        source: source.to_string(),
    }
}

fn public_error(status: u16, body: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(300).collect::<String>());

    match status {
        401 => format!("GitHub rejected the token (401): {message}"),
        403 if message.to_lowercase().contains("rate limit") => {
            format!("GitHub rate limit reached (403): {message}")
        }
        403 => format!("GitHub forbidden the request (403): {message}"),
        404 => format!("GitHub returned 404: {message}"),
        _ => format!("GitHub API {status}: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_graphql_mergeable_states() {
        assert_eq!(mergeable_flag(Some("MERGEABLE")), Some(true));
        assert_eq!(mergeable_flag(Some("CONFLICTING")), Some(false));
        assert_eq!(mergeable_flag(Some("UNKNOWN")), None);
        assert_eq!(mergeable_flag(None), None);
    }

    #[test]
    fn summarize_prefers_failure_and_counts() {
        let runs = vec![
            CheckRunDto {
                name: "ci".into(),
                kind: "check",
                state: CheckState::Success,
                url: None,
            },
            CheckRunDto {
                name: "lint".into(),
                kind: "check",
                state: CheckState::Failure,
                url: None,
            },
        ];
        let summary = summarize(&runs, CheckState::Success, "check-runs");
        assert_eq!(summary.total, 2);
        assert_eq!(summary.succeeded, 1);
        assert_eq!(summary.failed, 1);
        assert_eq!(summary.state, CheckState::Failure);
    }

    #[test]
    fn summarize_reports_pending() {
        let runs = vec![CheckRunDto {
            name: "ci".into(),
            kind: "check",
            state: CheckState::Pending,
            url: None,
        }];
        let summary = summarize(&runs, CheckState::Success, "check-runs");
        assert_eq!(summary.state, CheckState::Pending);
        assert_eq!(summary.pending, 1);
    }

    #[test]
    fn classifies_retryable_server_statuses() {
        assert!(is_retryable_status(500));
        assert!(is_retryable_status(502));
        assert!(is_retryable_status(503));
        assert!(is_retryable_status(504));
        assert!(!is_retryable_status(403));
        assert!(!is_retryable_status(404));
    }

    #[test]
    fn detects_server_errors_for_detail_fallback() {
        assert!(is_server_error("GitHub API 500: server busy"));
        assert!(is_server_error("GitHub API 502: bad gateway"));
        assert!(!is_server_error("GitHub API 404: not found"));
        assert!(!is_server_error("network error: timed out"));
    }
}
