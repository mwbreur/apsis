# Apsis roadmap

This document records product gaps and proposed capabilities identified during the December 2026 repository review. It is a planning document, not a promise or release commitment.

## Current product

Apsis combines a Python PR pre-review engine, a reusable GitHub Action, optional LLM-assisted review, supported lint autofixes, and a read-only Tauri desktop console. The current workflow is strongest as a repository-level automation tool.

## Enterprise readiness priorities

### 1. Central policy management

**Gap:** Policy is currently configured per repository in `.github/prereview.yml`. There is no central organization policy profile or policy-drift dashboard.

**Proposed capability:**
- Organization/team policy profiles with explicit per-repository overrides.
- Effective-policy view showing where each setting comes from.
- Drift reports for disabled checks, weakened severities, missing analysis workflows, and unsupported configurations.
- Versioned policy changes with review/approval controls.

### 2. Auditable review history

**Gap:** The current console focuses on live repository and pull-request state. It does not provide a durable organization-wide history of review decisions and configuration changes.

**Proposed capability:**
- Searchable review-run history keyed by repository, PR, commit SHA, and timestamp.
- Record check outcomes, finding identifiers, model/provider metadata, configuration revision, posting identity, and actions taken.
- Exportable JSON/CSV evidence for compliance workflows.
- Configurable retention and redaction; never persist access tokens or unnecessary source/prompt content.

### 3. Release and software supply-chain assurance

**Gap:** Desktop packaging is currently configured for the Windows NSIS target. Release assets should be accompanied by verifiable build metadata.

**Proposed capability:**
- Automated builds for each officially supported desktop platform.
- SHA-256 checksums, SBOMs, and build provenance/attestations.
- Platform signing/notarization when credentials are configured, with clear unsigned-build labeling.
- Automated version consistency checks across Python, frontend, Rust, and release tags.

### 4. Broader quality and security automation

**Gap:** The current test workflow runs the Python suite and Ruff. The desktop frontend and Rust code need dedicated CI coverage, and the repository has no visible dedicated dependency/security scanning workflow.

**Proposed capability:**
- GUI type-check and production-build CI, plus Rust tests on supported runners.
- Dependency update and vulnerability review automation.
- Static analysis and secret scanning with actionable, non-duplicated reporting.
- Optional SBOM/license policy checks for release builds.

### 5. Enterprise identity and access controls

**Gap:** The desktop console currently connects using a personal access token. The review workflow supports GitHub App identity, but the GUI does not expose a managed GitHub App/device authorization experience or role-specific console access.

**Proposed capability:**
- GitHub App installation-based authentication where practical.
- Least-privilege permission presets and an in-app permission explanation.
- Distinct auditor, maintainer, and policy-administrator capabilities if a central service is introduced.
- Clear separation between read-only console access and the engine's optional write permissions.

## Suggested delivery order

1. **Foundation:** complete GUI/Rust CI, dependency/security scanning, release version checks, and documented support matrix.
2. **Trust:** signed release artifacts, checksums, SBOM, and provenance.
3. **Governance:** central policy profiles and policy drift reporting.
4. **Auditability:** durable review history and export.
5. **Identity:** organization-aware GitHub App and role-based administration.

## Product boundaries to preserve

- The privileged workflow must never execute untrusted pull-request code.
- Analysis artifacts remain untrusted and must be validated against the current PR head.
- LLM findings remain advisory unless a repository explicitly opts into stricter policy.
- Apsis must not approve, merge, or close pull requests automatically.
- The standalone per-repository workflow must remain viable without a hosted control plane.
