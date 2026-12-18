# Feature proposal: signed multi-platform releases and provenance

**Status:** Proposed
**Priority:** High
**Scope:** Desktop distribution and software supply-chain assurance

## Problem

The current Tauri bundle configuration targets Windows NSIS. Apsis needs a clearly documented platform support matrix and a repeatable release pipeline that produces verifiable artifacts. Enterprise users need to know where a binary came from, what it contains, and whether it was signed.

## Goals

- Build supported desktop targets from version tags.
- Validate version consistency before publishing.
- Publish checksums, SBOMs, and provenance for each release.
- Sign/notarize artifacts when credentials and platform requirements are available.
- Make unsigned status explicit rather than implying trust.

## Functional requirements

1. **Support matrix:** explicitly declare supported OS/architecture combinations and required system dependencies.
2. **Version gate:** verify Python package, frontend, Rust/Tauri, and release tag versions are consistent or intentionally mapped.
3. **Build matrix:** build and test each supported target on its native runner where required.
4. **Artifact integrity:** generate SHA-256 checksums and a release manifest linking each artifact to tag and commit SHA.
5. **SBOM:** generate SPDX or CycloneDX inventories for Python, npm, and Rust dependencies.
6. **Provenance:** attach GitHub Actions build provenance/attestations to published artifacts.
7. **Signing:** support Windows signing and macOS signing/notarization when secrets are configured; publish a clear unsigned status when not configured.
8. **Release notes:** include supported platforms, known limitations, upgrade notes, and security-relevant changes.

## Security and reliability

- Pin third-party actions to immutable commit SHAs before treating the workflow as production hardened.
- Use least-privilege workflow permissions and environment protection for release publishing.
- Never expose signing credentials to pull-request workflows.
- Do not publish artifacts from untrusted fork PRs.
- Fail closed when checksums, SBOMs, or required provenance generation fails.

## Suggested implementation

1. Document currently supported targets and version sources.
2. Add a non-publishing release validation workflow for tags and manual runs.
3. Add build jobs per supported platform and artifact smoke tests.
4. Generate checksums and SBOMs; attach provenance.
5. Add optional signing/notarization using protected GitHub environments.
6. Document reproducibility limits and signing setup.

## Acceptance criteria

- A release tag produces artifacts only for declared supported targets.
- Every artifact has a SHA-256 checksum and release manifest.
- SBOMs cover Python, npm, and Rust dependency sets.
- Provenance links artifacts to repository, tag, commit, and workflow.
- Signing state is explicit and verifiable.
- Fork PRs cannot access release credentials or publish release assets.

## Out of scope for the first release

- Claiming bit-for-bit reproducible builds before that is demonstrated.
- Treating an unsigned binary as signed or verified.
- Expanding platform support without build and install testing.