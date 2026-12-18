# Feature proposal: GitHub App authentication for Apsis Console

**Status:** Proposed
**Priority:** High
**Scope:** Enterprise identity, least privilege, and safer onboarding

## Problem

The Apsis desktop console currently connects using a personal access token. The review workflow already supports GitHub App identity, but the GUI does not provide an equivalent managed authorization flow. PAT-based setup is less convenient for organizations and can create long-lived credential-management overhead.

## Goals

- Offer GitHub App-based authentication for the desktop console.
- Use least-privilege, installation-scoped access.
- Keep read-only console access separate from review-engine write permissions.
- Make required permissions understandable before authorization.
- Preserve a documented PAT fallback for local development where appropriate.

## Functional requirements

1. **Authorization flow:** use GitHub's supported device or browser-based authorization flow for a registered Apsis GitHub App; do not implement a custom password/token collection screen.
2. **Installation selection:** let the user select an organization/account and an installed App installation they are authorized to access.
3. **Permission transparency:** show requested repository and organization permissions, why they are needed, and which console features use them.
4. **Token lifecycle:** obtain short-lived installation tokens through a trusted backend/component, refresh safely, and handle expiry/revocation.
5. **Credential storage:** store only required credentials using OS-protected credential storage; never write tokens to logs, config files, crash reports, or telemetry.
6. **Access scope:** allow users to select repositories within the installation's granted scope; handle permission changes and removed installations cleanly.
7. **Mode separation:** read-only console mode must not gain review-write permissions. Engine write operations must remain explicitly configured and separately authorized.
8. **Fallback:** PAT support may remain for local development, with clear scope guidance and secure storage.

## Security architecture requirements

- Do not embed a GitHub App private key in the desktop binary.
- Do not treat a client-side secret as confidential.
- Prefer GitHub's supported user/device authorization for identity and a trusted service for installation-token minting, or another documented secure architecture.
- Validate state/nonce and callback origins for browser-based authorization.
- Use OS keychain APIs and redact all credential-bearing errors.
- Make logout/revocation remove locally stored credentials and cached installation tokens.
- Request only permissions required by the read-only console.

## Suggested implementation

1. Define the read-only console permission matrix and threat model.
2. Select an authentication architecture that does not ship private keys or confidential client secrets.
3. Add a mockable auth provider interface and tests for expiry, revocation, and scope mismatch.
4. Implement the supported GitHub App authorization/installation selection flow.
5. Add secure OS credential storage and migration guidance from PATs.
6. Add UI states for authorization, installation selection, insufficient permissions, token expiry, and logout.

## Acceptance criteria

- A user can authorize the console without manually pasting a long-lived PAT.
- No GitHub App private key or confidential secret is embedded in the desktop app.
- Tokens are short-lived where the selected GitHub flow supports it and are stored using OS-protected storage.
- The console cannot perform review-write operations with its read-only credentials.
- Permission requirements and repository scope are visible before use.
- Expired, revoked, or narrowed permissions produce actionable UI feedback.
- PAT fallback remains explicit and securely handled if retained.

## Out of scope for the first release

- Apsis-hosted identity service without a separate threat model and operational plan.
- Embedding organization credentials in the client.
- Granting broad organization administration permissions to the desktop console.