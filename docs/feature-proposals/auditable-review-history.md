# Feature proposal: auditable review history and reporting

**Status:** Proposed
**Priority:** High
**Scope:** Traceability, compliance evidence, and operational visibility

## Problem

The current Apsis console is primarily a read-only view of current GitHub repository and pull-request state. Teams need a durable record of what Apsis reviewed, which commit and policy were used, what findings were produced, and which actions were taken.

## Goals

- Provide searchable, durable review-run history.
- Make review outcomes reproducible and attributable.
- Export concise evidence for internal audit and compliance processes.
- Avoid retaining secrets or unnecessary source-code content.

## Functional requirements

1. **Run identity:** stable run ID, repository, PR number, head/base commit SHA, workflow run URL, start/end timestamps, and outcome.
2. **Review metadata:** Apsis version, check pack versions, policy revision/hash, LLM provider and model ID when used, and relevant configuration identifiers.
3. **Findings:** stable finding ID, check/source, severity, file and line reference, status, and links to the PR comment or suggestion. Store minimal excerpts only when explicitly required.
4. **Actions:** record comments, suggestions, supported fixes, retries, and failures with actor identity and timestamps.
5. **Search and filters:** repository, PR, commit, severity, finding status, time range, policy version, and workflow outcome.
6. **Exports:** JSON and CSV initially, with stable documented schemas.
7. **Retention:** configurable retention, deletion, and export controls; document what is stored and for how long.
8. **Console:** add review-history views and links back to the authoritative GitHub workflow and PR.

## Security and privacy

- Never store GitHub tokens, provider API keys, or raw authorization headers.
- Redact secrets before persistence and export.
- Avoid storing full prompts, complete diffs, or source files by default.
- Enforce repository/organization access boundaries on every query and export.
- Make audit records append-only where feasible; represent corrections as new events.
- Clearly distinguish a review finding from a human-approved decision.

## Suggested implementation

1. Define a versioned, minimal audit event schema.
2. Emit structured events from existing workflow stages without changing review decisions.
3. Start with workflow artifacts or GitHub checks-linked JSON for standalone installations.
4. Add an optional storage adapter and retention policy for longer-lived history.
5. Add console search, filters, and export once the storage contract is stable.

## Acceptance criteria

- A review can be traced to an exact repository, PR head SHA, Apsis version, and policy revision.
- Every automated write/action is represented with timestamp and actor identity.
- Exported records contain no credentials or unredacted secrets.
- Access controls prevent cross-repository or cross-organization data leakage.
- Users can configure retention and understand the consequences.
- The standalone workflow can emit useful audit evidence without a hosted service.

## Out of scope for the first release

- Claims of regulatory certification.
- Storing full source code or model prompts as a default audit strategy.
- Treating LLM output as an authoritative approval.