# Apsis roadmap and next-release gate

This roadmap tracks implementation work from the December 2026 review. A feature is not complete merely because its proposal document exists; the implementation and its checks must be merged before release.

## Implementation PRs in progress

| Area | Implementation | Remaining before full enterprise capability |
| --- | --- | --- |
| Quality and security automation | [PR #9](https://github.com/mwbreur/apsis/pull/9) | Merge after Linux/Windows Python matrix, Rust tests, CodeQL and dependency audit are green. |
| Release integrity | [PR #10](https://github.com/mwbreur/apsis/pull/10) | Current automated target is Windows NSIS. macOS/Linux builds and platform signing/notarization need native runners and maintainer credentials. |
| Central policy | [PR #11](https://github.com/mwbreur/apsis/pull/11) | Local-first deterministic resolver is implemented. A trusted remote profile source, organization approval workflow and Console drift UI remain. |
| Audit history | [PR #12](https://github.com/mwbreur/apsis/pull/12) | Local JSONL history and JSON/CSV export are implemented. Central multi-user storage, retention automation, tamper-evident storage and Console search remain. |
| GitHub App identity | [PR #13](https://github.com/mwbreur/apsis/pull/13) | Device flow and token refresh are implemented. The maintainer must register a GitHub App and enable Device Flow; each user supplies its Client ID. |

## Next-release checklist

- [ ] Merge PR #9 only after all Python, Windows, Rust, GUI and security checks pass.
- [ ] Merge PR #10 after validating the version gate and running the tagged Windows release workflow.
- [ ] Merge PR #11 after policy precedence, required constraints and forbidden overrides tests pass.
- [ ] Merge PR #12 after audit redaction, file permissions and JSON/CSV export tests pass.
- [ ] Merge PR #13 after Rust compilation, frontend checks and device-flow/token-refresh review pass.
- [ ] Register the GitHub App, enable Device Flow, and verify its read-only permissions before advertising App sign-in.
- [ ] Confirm the release tag matches Python, npm, Cargo and Tauri versions.
- [ ] Verify the published SHA-256 manifest, SPDX SBOM and provenance attestation.
- [ ] Keep the release labeled unsigned until Authenticode signing is configured and verified.

## Enterprise features not yet complete

### Central policy management
The resolver is local-first and does not fetch organization policy itself. The next stage needs a GitHub App-backed or administrator-controlled source, immutable policy revision pinning, drift detection and a Console view. A PR must never supply the trusted policy used to evaluate itself.

### Auditable review history
The JSONL event log is intentionally local and allow-listed. A future central store must enforce organization/repository boundaries, retention and deletion, actor attribution, secret redaction, append-only/tamper-evident semantics and export authorization.

### Multi-platform releases
Only Windows NSIS is configured today. macOS and Linux must be added as explicit supported targets only after native build, install and smoke tests are available. Signing/notarization credentials must be protected from pull-request workflows.

### Enterprise access control
The desktop Console remains a read-only client. It must not receive a GitHub App private key. Role-based policy administration requires a trusted service/API and must not be simulated by local UI flags.

## Product boundaries

- The privileged workflow must never execute untrusted pull-request code.
- Analysis artifacts remain untrusted and must be validated against the current PR head.
- LLM findings remain advisory unless a repository explicitly opts into stricter policy.
- Apsis must not approve, merge or close pull requests automatically.
- The standalone per-repository workflow must remain viable without a hosted control plane.
