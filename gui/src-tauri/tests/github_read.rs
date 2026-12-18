use apsis_console_lib::github::Api;

/// Read-only smoke test against the real GitHub API.
/// Set GITHUB_TOKEN to a token with read access to the test repositories.
#[tokio::test]
async fn reads_repositories_and_pr_detail() {
    let Ok(token) = std::env::var("GITHUB_TOKEN") else {
        eprintln!("GITHUB_TOKEN not set; skipping live GitHub test");
        return;
    };

    let api = Api::from_token(token);

    let repos = api.list_repos(30).await.expect("list repositories");
    assert!(
        repos
            .iter()
            .any(|repo| repo.name_with_owner == "mwbreur/apsis"),
        "expected mwbreur/apsis in repository list"
    );
    assert!(
        repos
            .iter()
            .any(|repo| repo.name_with_owner == "mwbreur/ValkyrieSSH"),
        "expected mwbreur/ValkyrieSSH in repository list"
    );

    let prs = api
        .list_prs("tauri-apps", "tauri", 5)
        .await
        .expect("list pull requests");
    assert!(
        !prs.is_empty(),
        "expected at least one open pull request in tauri-apps/tauri"
    );

    let pr = &prs[0];
    assert!(!pr.head_ref.is_empty());
    assert!(!pr.base_ref.is_empty());
    assert!(!pr.url.is_empty());

    let detail = api
        .get_pr("tauri-apps", "tauri", pr.number)
        .await
        .expect("get pull request detail");

    assert_eq!(detail.number, pr.number);
    assert!(!detail.head_sha.is_empty());
    assert_eq!(detail.checks.total, detail.check_runs.len() as u32);

    println!(
        "PR #{}: {} | checks={} runs={} source={}",
        detail.number,
        detail.title,
        detail.checks.state,
        detail.check_runs.len(),
        detail.checks.source
    );
}
