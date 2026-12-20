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
    // Refs may be null when the branch was deleted (merged/closed PRs); when
    // present they must be non-empty.
    for p in &prs {
        if let Some(head) = &p.head_ref {
            assert!(
                !head.is_empty(),
                "PR #{} head ref present but empty",
                p.number
            );
        }
        if let Some(base) = &p.base_ref {
            assert!(
                !base.is_empty(),
                "PR #{} base ref present but empty",
                p.number
            );
        }
    }
    assert!(!pr.url.is_empty());

    let detail = api
        .get_pr("tauri-apps", "tauri", pr.number)
        .await
        .expect("get pull request detail");

    assert_eq!(detail.number, pr.number);
    assert!(!detail.head_sha.is_empty());
    assert_eq!(detail.checks.total, detail.check_runs.len() as u32);

    // Issue #58 regression: merged PRs whose head branch was deleted report
    // "headRef": null. Listing a repo with such PRs must deserialize instead
    // of failing with "invalid type: null, expected struct ListRef".
    let limbo = api
        .list_prs("mwbreur", "Limbo", 10)
        .await
        .expect("list mwbreur/Limbo pull requests (issue #58 regression)");
    let null_heads = limbo.iter().filter(|p| p.head_ref.is_none()).count();
    println!(
        "Limbo: {} PRs listed, {} with deleted head ref",
        limbo.len(),
        null_heads
    );

    println!(
        "PR #{}: {} | checks={} runs={} source={}",
        detail.number,
        detail.title,
        detail.checks.state,
        detail.check_runs.len(),
        detail.checks.source
    );
}
