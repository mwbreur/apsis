# Apsis roadmap and next-release gate

This roadmap tracks implementation work from the December 2026 review. A feature is not complete merely because its proposal document exists; the implementation and its checks must be merged before release.

## Implementation complete (shipped in 0.0.9)

| Area | Work items | Status |
| --- | --- | --- |
| Console data scale | #47 #48 | Shipped — cursor pagination, persisted review history, real-data dashboard metrics |
| Evaluation & export | #50 #51 | Shipped —  suite with baseline comparison, SARIF/JSON export |
| LLM operations | #53 | Shipped — provider health checks, per-scan budget guardrail, automatic fallback chain |
| Enterprise policy & audit | #54 #55 | Shipped — RBAC-gated tamper-evident audit export, trusted policy sources pinned to immutable revisions |
| GitHub Enterprise | #49 #52 | Shipped — fail-closed GHE host profiles with per-host credential accounts |
| Desktop testing | #56 | Shipped — Playwright end-to-end specs and axe accessibility gates (docs/testing.md) |

## Implementation complete (shipped in 0.0.8)

| Area | Implementation | Status |
| --- | --- | --- |
| Quality and security automation | [PR #9](https://github.com/mwbreur/apsis/pull/9) | Merged — Python matrix, Rust tests, CodeQL, dependency review, Dependabot |
| Release integrity | [PR #10](https://github.com/mwbreur/apsis/pull/10) | Merged — version gate, Windows NSIS builds, SHA-256 manifests, SPDX SBOM, provenance |
| Central policy | [PR #11](https://github.com/mwbreur/apsis/pull/11) | Merged — local-first deterministic resolver, resolver CLI |
| Audit history | [PR #12](https://github.com/mwbreur/apsis/pull/12) | Merged — local JSONL history, JSON/CSV export |
| GitHub App identity | [PR #13](https://github.com/mwbreur/apsis/pull/13) | Merged — device flow, token refresh, keyring-backed credential status |

## Next-release checklist

- [x] Confirm the release tag matches Python, npm, Cargo and Tauri versions — done for v0.0.15 (pyproject, package.json/lock, Cargo.toml/lock, tauri.conf.json all aligned; evals baseline `engine_version` synced)
- [x] Verify the published SHA-256 manifest, SPDX SBOM and provenance attestation — v0.0.15 release run: all 5 jobs success, AppImage checksum verified against SHA256SUMS-linux.txt
- [ ] Keep the release labeled unsigned until Authenticode signing is configured and verified
- [ ] Register the GitHub App, enable Device Flow, and verify its read-only permissions before advertising App sign-in

## Enterprise features planned for future releases

### Central policy management
The resolver is local-first and does not fetch organization policy itself. The next stage needs a GitHub App-backed or administrator-controlled source, immutable policy revision pinning, drift detection and a Console view. A PR must never supply the trusted policy used to evaluate itself.

### Auditable review history
The JSONL event log is intentionally local and allow-listed. A future central store must enforce organization/repository boundaries, retention and deletion, actor attribution, secret redaction, append-only/tamper-evident semantics and export authorization.

### Multi-platform releases
Windows NSIS is configured today. macOS DragNDrop and Linux AppImage builds are produced by the release workflow but release-level signing/notarization is not yet configured. Signing/notarization credentials must be protected from pull-request workflows.

### Enterprise access control
The desktop Console remains a read-only client. It must not receive a GitHub App private key. Role-based policy administration requires a trusted service/API and must not be simulated by local UI flags.

## Product boundaries

- The privileged workflow must never execute untrusted pull-request code.
- Analysis artifacts remain untrusted and must be validated against the current PR head.
- LLM findings remain advisory unless a repository explicitly opts into stricter policy.
- Apsis must not approve, merge or close pull requests automatically.
- The standalone per-repository workflow must remain viable without a hosted control plane.
