# Feature proposal: organization-wide policy management

**Status:** Proposed
**Priority:** High
**Scope:** Enterprise governance across multiple GitHub repositories

## Problem

Apsis currently relies on repository-local `.github/prereview.yml` configuration. This is a good default for independent projects, but organizations need to define a consistent baseline across many repositories and identify policy drift without manually inspecting each repository.

## Goals

- Define reusable organization and team policy profiles.
- Support explicit repository-level overrides without hiding inherited settings.
- Show the effective policy and the source of each setting.
- Detect and report drift from required organization policy.
- Keep standalone repository configuration fully supported.

## Functional requirements

1. **Policy profiles:** versioned named profiles with required checks, severities, review modes, LLM constraints, and autofix permissions.
2. **Inheritance:** organization baseline, optional team profile, then repository overrides. Precedence must be deterministic and visible.
3. **Effective-policy explanation:** show each effective value, its source, and why an override is permitted or rejected.
4. **Drift detection:** identify missing workflows, disabled mandatory checks, weakened severities, unsupported settings, and stale policy revisions.
5. **Change governance:** policy changes are versioned, attributable, reviewable, and auditable. Support staged rollout and rollback.
6. **Compatibility:** repositories without central management continue to use local configuration exactly as today.

## Security and trust

- Never allow an untrusted pull request to change the trusted organization policy used to evaluate that same pull request.
- Fetch central policy only from an authenticated trusted source and pin/record the policy revision used for each run.
- Treat repository overrides as untrusted until validated against organization constraints.
- Do not require a hosted Apsis service for the standalone mode.
- Separate policy read, policy administration, and review-write permissions.

## Suggested implementation

1. Define a versioned policy schema and deterministic merge/validation library.
2. Add unit tests for precedence, invalid values, forbidden overrides, and schema migration.
3. Add a local CLI command to resolve and explain effective policy.
4. Add an optional organization policy source adapter (GitHub repository or GitHub App installation).
5. Add policy drift reporting to the console after the policy API is stable.

## Acceptance criteria

- A maintainer can resolve the effective policy for a repository and see the source of every setting.
- A centrally required check cannot be silently disabled by a repository override.
- Every review run records the exact policy revision and effective configuration hash.
- Policy changes can be rolled back and are attributable.
- Existing local-only configurations remain backward compatible.

## Out of scope for the first release

- A mandatory hosted control plane.
- Automatic changes to repository configuration without explicit authorization.
- Policy changes originating from untrusted PR branches.