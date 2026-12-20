//! GitHub read access for the console.
//!
//! Everything here is read-only: repository/PR metadata and check runs. The engine
//! (Apsis) remains the only component that writes to GitHub. Tokens are read from the
//! OS keyring by the Tauri commands; this module never sees a token in a URL or argv.
//!
//! Issue #52: every request goes to endpoints derived from the validated host
//! profile ([`crate::host::HostProfile`]) — GitHub.com keeps its fixed public
//! API URLs, an Enterprise Server instance gets `{host}/api/v3` and
//! `{host}/graphql`. There is no way to point the client at an arbitrary API URL.

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::host::HostProfile;

// --------------------------------------------------------------------------- DTOs

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    pub login: String,
    pub avatar_url: String,
}

/// Cursor-paginated list responses (issue #47). `end_cursor` feeds the next
/// request's `after` variable; `has_next_page` drives the "load more" UI.
#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RepoPageDto {
    pub items: Vec<RepoDto>,
    pub end_cursor: Option<String>,
    pub has_next_page: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct PrPageDto {
    pub items: Vec<PrDto>,
    pub end_cursor: Option<String>,
    pub has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListPageInfo {
    end_cursor: Option<String>,
    has_next_page: bool,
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
    /// Lifecycle state from GitHub: OPEN, CLOSED or MERGED. Never derived from
    /// `mergeable` — that field describes clean-mergeability, not whether the PR
    /// was merged (issue #46).
    pub state: PrState,
    /// Timestamp the PR was merged at, present only for MERGED PRs.
    pub merged_at: Option<String>,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub mergeable: Option<bool>,
    pub labels: Vec<LabelDto>,
    pub checks: CheckState,
    pub created_at: String,
    pub updated_at: String,
    pub url: String,
    /// Branch names, exactly as GitHub reports them: `None` when the ref came
    /// back null (merged PRs whose head branch was deleted report
    /// `"headRef": null` and must not fail the whole page deserialization).
    pub head_ref: Option<String>,
    pub base_ref: Option<String>,
}

#[derive(Debug, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

impl PrState {
    /// Maps the GraphQL `PullRequest.state` enum. Unknown values fall back to
    /// OPEN so an unrecognised lifecycle never silently disappears from the
    /// default (open) filter.
    pub fn from_graphql(value: &str) -> Self {
        match value {
            "CLOSED" => Self::Closed,
            "MERGED" => Self::Merged,
            _ => Self::Open,
        }
    }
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
    pub head_ref: Option<String>,
    pub base_ref: Option<String>,
    pub head_sha: String,
    pub checks: CheckSummaryDto,
    pub check_runs: Vec<CheckRunDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListPrNode {
    number: u64,
    title: String,
    is_draft: bool,
    state: String,
    merged_at: Option<String>,
    mergeable: Option<String>,
    additions: u64,
    deletions: u64,
    changed_files: u64,
    url: String,
    created_at: String,
    updated_at: String,
    author: Option<ListAuthor>,
    labels: Option<ListLabels>,
    head_ref: Option<ListRef>,
    base_ref: Option<ListRef>,
    commits: ListCommits,
}

#[derive(Deserialize)]
struct ListAuthor {
    login: String,
}

#[derive(Deserialize)]
struct ListLabels {
    nodes: Vec<ListLabel>,
}

#[derive(Deserialize)]
struct ListLabel {
    name: String,
    color: String,
}

#[derive(Deserialize)]
struct ListRef {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListCommits {
    nodes: Vec<ListCommitNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListCommitNode {
    commit: ListCommit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListCommit {
    status_check_rollup: Option<ListRollup>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListRollup {
    state: Option<String>,
}

/// The list query requests every lifecycle state (OPEN, CLOSED, MERGED) so the
/// console can filter by open/closed/merged/draft client-side (issue #46).
fn list_prs_query() -> &'static str {
    r#"
        query RepoPullRequests($owner: String!, $name: String!, $first: Int!, $after: String) {
          repository(owner: $owner, name: $name) {
            pullRequests(
              first: $first
              after: $after
              states: [OPEN, CLOSED, MERGED]
              orderBy: {field: UPDATED_AT, direction: DESC}
            ) {
              pageInfo { endCursor hasNextPage }
              nodes {
                number
                title
                isDraft
                state
                mergedAt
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
                      statusCheckRollup { state }
                    }
                  }
                }
              }
            }
          }
        }
    "#
}

fn map_list_pr(pr: ListPrNode) -> PrDto {
    PrDto {
        number: pr.number,
        title: pr.title,
        author: pr
            .author
            .map(|a| a.login)
            .unwrap_or_else(|| "unknown".into()),
        draft: pr.is_draft,
        state: PrState::from_graphql(&pr.state),
        merged_at: pr.merged_at,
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
        created_at: pr.created_at,
        updated_at: pr.updated_at,
        url: pr.url,
        head_ref: pr.head_ref.map(|r| r.name),
        base_ref: pr.base_ref.map(|r| r.name),
    }
}

/// Issue #57: only https targets may receive a redirected authenticated call;
/// http is tolerated solely for loopback hosts (documented local test mode).
/// Cross-host credential leaks are handled in two layers: this policy refuses
/// insecure redirect targets outright, and reqwest strips sensitive headers
/// (the `bearer_auth` Authorization header included) whenever a redirect crosses
/// to a different host or port, so the token can never follow a redirect to
/// another origin.
fn redirect_target_allowed(url: &reqwest::Url) -> bool {
    match url.scheme() {
        "https" => true,
        "http" => matches!(
            url.host_str(),
            Some("localhost") | Some("127.0.0.1") | Some("::1")
        ),
        _ => false,
    }
}

fn redirect_policy() -> reqwest::redirect::Policy {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let hops = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hops);
    reqwest::redirect::Policy::custom(move |attempt| {
        if counter.fetch_add(1, Ordering::Relaxed) >= 5 {
            return attempt.error("too many redirects");
        }
        if !redirect_target_allowed(attempt.url()) {
            return attempt
                .error("refusing redirect of an authenticated request to insecure target");
        }
        attempt.follow()
    })
}

// --------------------------------------------------------------------------- HTTP client

pub struct Api {
    client: reqwest::Client,
    token: String,
    /// The validated host this client is allowed to talk to. Endpoints are
    /// derived from it; nothing else can redirect the token elsewhere.
    profile: HostProfile,
}

impl Api {
    /// Client for the default GitHub.com host (kept for callers that do not
    /// carry a profile, e.g. the GitHub-only live smoke test).
    pub fn from_token(token: String) -> Self {
        Self::with_token(HostProfile::github(), token)
    }

    /// Client bound to one validated host profile. All REST and GraphQL URLs
    /// are derived from `profile`; the token is only ever sent there.
    pub fn with_token(profile: HostProfile, token: String) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("apsis-console")
            .timeout(std::time::Duration::from_secs(30))
            // Issue #57: an authenticated request must never be redirected to a
            // plaintext (or non-http(s)) destination; loopback stays allowed for
            // local test mode, and the hop count is capped.
            .redirect(redirect_policy())
            .build()
            .expect("build HTTP client");
        Self {
            client,
            token,
            profile,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.profile.rest_base(), path)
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
                .post(self.profile.graphql_url())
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
        Ok(self.list_repos_page(first, None).await?.items)
    }

    /// Cursor-paginated repository listing (issue #47). With `after: None` this
    /// fetches the same first page as before — GitHub treats a missing/null
    /// `after` as "start from the beginning" — so default behavior is unchanged.
    pub async fn list_repos_page(
        &self,
        first: u32,
        after: Option<String>,
    ) -> Result<RepoPageDto, String> {
        #[derive(Deserialize)]
        struct Response {
            viewer: Viewer,
        }
        #[derive(Deserialize)]
        struct Viewer {
            repositories: Repos,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Repos {
            nodes: Vec<RepoNode>,
            page_info: ListPageInfo,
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
            query ViewerRepos($first: Int!, $after: String) {
              viewer {
                repositories(
                  first: $first
                  after: $after
                  orderBy: {field: PUSHED_AT, direction: DESC}
                ) {
                  pageInfo { endCursor hasNextPage }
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

        // Omit `after` entirely when no cursor was passed: the GraphQL request
        // then matches the pre-pagination shape and fetches the first page.
        let mut variables = serde_json::json!({ "first": first });
        if let Some(cursor) = after {
            variables["after"] = serde_json::Value::String(cursor);
        }

        let response: Response = self.gql(query, variables).await?;
        let repositories = response.viewer.repositories;

        Ok(RepoPageDto {
            items: repositories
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
                .collect(),
            end_cursor: repositories.page_info.end_cursor,
            has_next_page: repositories.page_info.has_next_page,
        })
    }

    pub async fn list_prs(
        &self,
        owner: &str,
        name: &str,
        first: u32,
    ) -> Result<Vec<PrDto>, String> {
        Ok(self.list_prs_page(owner, name, first, None).await?.items)
    }

    /// Cursor-paginated PR listing (issue #47). `after: None` fetches the same
    /// first page as before; a cursor continues past the loaded pages.
    pub async fn list_prs_page(
        &self,
        owner: &str,
        name: &str,
        first: u32,
        after: Option<String>,
    ) -> Result<PrPageDto, String> {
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
        #[serde(rename_all = "camelCase")]
        struct Prs {
            nodes: Vec<ListPrNode>,
            page_info: ListPageInfo,
        }

        // Omit `after` entirely when no cursor was passed so the request keeps
        // its pre-pagination shape and fetches the first page.
        let mut variables = serde_json::json!({
            "owner": owner,
            "name": name,
            "first": first,
        });
        if let Some(cursor) = after {
            variables["after"] = serde_json::Value::String(cursor);
        }

        let response: Response = self.gql(list_prs_query(), variables).await?;
        let pull_requests = response.repository.pull_requests;

        Ok(PrPageDto {
            items: pull_requests.nodes.into_iter().map(map_list_pr).collect(),
            end_cursor: pull_requests.page_info.end_cursor,
            has_next_page: pull_requests.page_info.has_next_page,
        })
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
            head_ref: Option<RefFull>,
            base_ref: Option<Ref>,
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
            head_ref: pr.head_ref.map(|r| r.name),
            base_ref: pr.base_ref.map(|r| r.name),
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
            head: Option<Head>,
            base: Option<Ref>,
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

        let head_sha = pr.head.as_ref().map(|h| h.sha.clone()).unwrap_or_default();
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
            head_ref: pr.head.map(|h| h.r#ref),
            base_ref: pr.base.map(|r| r.r#ref),
            head_sha,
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
    fn maps_graphql_pr_states() {
        assert_eq!(PrState::from_graphql("OPEN"), PrState::Open);
        assert_eq!(PrState::from_graphql("CLOSED"), PrState::Closed);
        assert_eq!(PrState::from_graphql("MERGED"), PrState::Merged);
        // Unknown lifecycle values fall back to OPEN so they stay visible in the
        // default filter instead of silently vanishing.
        assert_eq!(PrState::from_graphql("WEIRD"), PrState::Open);
    }

    #[test]
    fn pr_state_serializes_as_uppercase_for_the_frontend() {
        assert_eq!(serde_json::to_value(PrState::Open).unwrap(), "OPEN");
        assert_eq!(serde_json::to_value(PrState::Closed).unwrap(), "CLOSED");
        assert_eq!(serde_json::to_value(PrState::Merged).unwrap(), "MERGED");
    }

    #[test]
    fn list_pr_query_requests_all_states_and_merged_metadata() {
        let query = list_prs_query();
        // Issue #46: the console must receive closed and merged PRs, not just OPEN.
        assert!(query.contains("states: [OPEN, CLOSED, MERGED]"));
        assert!(query.contains("state"));
        assert!(query.contains("mergedAt"));
        assert!(query.contains("createdAt"));
        assert!(query.contains("isDraft"));
    }

    #[test]
    fn list_queries_expose_cursor_pagination() {
        // Issue #47: the PR query must carry pageInfo and an optional after cursor.
        let query = list_prs_query();
        assert!(query.contains("$after: String"));
        assert!(query.contains("after: $after"));
        assert!(query.contains("pageInfo { endCursor hasNextPage }"));
    }

    #[test]
    fn page_info_parses_end_cursor_and_has_next_page() {
        let info: ListPageInfo = serde_json::from_value(serde_json::json!({
            "endCursor": "Y3Vyc29yOnYyOpHO",
            "hasNextPage": true
        }))
        .unwrap();
        assert_eq!(info.end_cursor.as_deref(), Some("Y3Vyc29yOnYyOpHO"));
        assert!(info.has_next_page);
    }

    #[test]
    fn page_dtos_serialize_camel_case_for_the_frontend() {
        let value = serde_json::to_value(RepoPageDto {
            items: vec![],
            end_cursor: None,
            has_next_page: false,
        })
        .unwrap();
        assert_eq!(value["items"].as_array().unwrap().len(), 0);
        assert!(value["endCursor"].is_null());
        assert_eq!(value["hasNextPage"], false);
    }

    fn list_pr_node(state: &str, merged_at: Option<&str>, mergeable: Option<&str>) -> ListPrNode {
        let mut value = serde_json::json!({
            "number": 7,
            "title": "test",
            "isDraft": false,
            "state": state,
            "additions": 1,
            "deletions": 2,
            "changedFiles": 3,
            "url": "https://github.com/o/r/pull/7",
            "createdAt": "2026-11-01T00:00:00Z",
            "updatedAt": "2026-12-01T00:00:00Z",
            "author": { "login": "dev" },
            "labels": { "nodes": [] },
            "headRef": { "name": "feature" },
            "baseRef": { "name": "main" },
            "commits": {
                "nodes": [{ "commit": { "statusCheckRollup": { "state": "SUCCESS" } } }]
            }
        });
        if let Some(merged) = merged_at {
            value["mergedAt"] = serde_json::Value::String(merged.to_string());
        }
        value["mergeable"] = match mergeable {
            Some(v) => serde_json::Value::String(v.to_string()),
            None => serde_json::Value::Null,
        };
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn map_list_pr_carries_state_and_merged_at() {
        let node = list_pr_node("MERGED", Some("2026-12-01T00:00:00Z"), Some("MERGEABLE"));
        let dto = map_list_pr(node);
        assert_eq!(dto.state, PrState::Merged);
        assert_eq!(dto.merged_at.as_deref(), Some("2026-12-01T00:00:00Z"));
        assert_eq!(dto.mergeable, Some(true));
        assert_eq!(dto.created_at, "2026-11-01T00:00:00Z");
        assert_eq!(dto.checks, CheckState::Success);
    }

    #[test]
    fn map_list_pr_closed_without_merge_timestamp() {
        let node = list_pr_node("CLOSED", None, None);
        let dto = map_list_pr(node);
        assert_eq!(dto.state, PrState::Closed);
        assert_eq!(dto.merged_at, None);
        // mergeable UNKNOWN maps to None — it must never be read as "merged".
        assert_eq!(dto.mergeable, None);
    }

    #[test]
    fn map_list_pr_mergeable_open_pr_is_not_merged() {
        // The issue #46 regression: a mergeable OPEN PR must stay OPEN.
        let node = list_pr_node("OPEN", None, Some("MERGEABLE"));
        let dto = map_list_pr(node);
        assert_eq!(dto.state, PrState::Open);
        assert_eq!(dto.merged_at, None);
        assert_eq!(dto.mergeable, Some(true));
    }

    #[test]
    fn map_list_pr_tolerates_null_head_and_base_refs() {
        // GitHub reports headRef/baseRef as null when the referenced branch
        // was deleted — the norm for merged PRs after branch cleanup. The list
        // query must deserialize such nodes instead of failing the whole page
        // with "invalid type: null, expected struct ListRef" (v0.0.9 report).
        let value = serde_json::json!({
            "number": 13,
            "title": "merged with deleted branch",
            "isDraft": false,
            "state": "MERGED",
            "mergedAt": "2026-12-13T21:23:11Z",
            "mergeable": "UNKNOWN",
            "additions": 6,
            "deletions": 6,
            "changedFiles": 2,
            "url": "https://github.com/o/r/pull/13",
            "createdAt": "2026-12-13T21:23:03Z",
            "updatedAt": "2026-12-13T21:23:15Z",
            "author": { "login": "dev" },
            "labels": { "nodes": [] },
            "headRef": null,
            "baseRef": { "name": "main" },
            "commits": {
                "nodes": [{ "commit": { "statusCheckRollup": { "state": "SUCCESS" } } }]
            }
        });
        let dto = map_list_pr(serde_json::from_value::<ListPrNode>(value.clone()).unwrap());
        assert_eq!(dto.head_ref, None);
        assert_eq!(dto.base_ref.as_deref(), Some("main"));
        assert_eq!(dto.state, PrState::Merged);

        // Both refs null must deserialize too.
        let mut both_null = value;
        both_null["baseRef"] = serde_json::Value::Null;
        let dto = map_list_pr(serde_json::from_value::<ListPrNode>(both_null).unwrap());
        assert_eq!(dto.head_ref, None);
        assert_eq!(dto.base_ref, None);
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

#[cfg(test)]
mod redirect_tests {
    use super::redirect_target_allowed;

    #[test]
    fn https_targets_are_allowed_and_plaintext_is_refused() {
        let ok = reqwest::Url::parse("https://api.github.com/x").unwrap();
        assert!(redirect_target_allowed(&ok));
        let plain = reqwest::Url::parse("http://example.com/blob").unwrap();
        assert!(!redirect_target_allowed(&plain));
        let local = reqwest::Url::parse("http://127.0.0.1:8080/x").unwrap();
        assert!(redirect_target_allowed(&local));
        let ws = reqwest::Url::parse("ws://evil.example").unwrap();
        assert!(!redirect_target_allowed(&ws));
    }
}
