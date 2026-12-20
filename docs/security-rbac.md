# Trusted administration, RBAC and audit — threat model & control plane (issue #54)

Apsis has two execution contexts with fundamentally different trust levels:

1. **The desktop Console / GitHub Action** — runs on a user's machine or CI runner.
   It is treated as **untrusted for authorization purposes**. Anything it can do,
   a compromised client, a revoked user or hostile local state can also do.
2. **A trusted control plane** — an administrator-controlled service or GitHub App
   workflow operating server-side against GitHub's API with scoped credentials.
   Only this context may authorize privileged actions.

`prbot/rbac.py` encodes the split: roles are only meaningful when asserted by a
`source="trusted-service"` principal, and privileged actions
(`change_policy`, `approve_exception`, `manage_sources`) are flagged
**trusted-service-only** — no local UI flag can grant them.

## Role & permission matrix

| Action | viewer | reviewer | policy_admin | auditor | Trusted service only? |
|---|---|---|---|---|---|
| `view` (repos, PRs, effective policy) | ✓ | ✓ | ✓ | ✓ | no |
| `review_pr` (run/inspect reviews) | – | ✓ | ✓ | – | no |
| `view_policy` (inheritance + revision) | ✓ | ✓ | ✓ | ✓ | no |
| `export_audit` (redacted) | – | – | ✓ | ✓ | no |
| `change_policy` | – | – | ✓ | – | **yes** |
| `approve_exception` | – | – | ✓ | – | **yes** |
| `manage_sources` (policy sources, pins) | – | – | ✓ | – | **yes** |

Unknown actions and unknown assertion sources fail closed (`AuthorizationError`).

## Threat model

### Compromised desktop client
* It holds no authority: role assertions from local UI state are rejected by
  `authorize()` unless the provenance is a trusted service.
* It cannot widen what GitHub permits it to do — the Console remains read-only
  for GitHub operations; pushes/merges happen only through the reviewed, scoped
  engine launcher paths (binary allowlist, scoped token handover).
* Leaked local credentials are bound to one host and scoped per repository by the
  existing transport hardening; they grant at most what that token already grants.

### Revoked users
* Revocation is enforced server-side: a trusted service re-checks identity/role on
  every privileged call, so a stale or replayed local assertion confers nothing.
* Audit records keep `actor`, `role`, `action`, `target`, `reason`, policy
  `before`/`after` revisions and timestamps in a **hash chain** — removing or
  rewriting any past record breaks verification of all successors, so revocation
  history cannot be silently erased.

### Cross-organization access
* Policy sources are pinned to explicit `owner/repo` + immutable commit SHA;
  a moved or forged ref is refused (`PolicySourceError`). Tokens are host-scoped,
  so a token from org A is never presented to org B's endpoint.
* Every review records the exact policy revision that judged it, making
  cross-org policy substitution auditable and reproducible via `drift_report`.

## Audit integrity & retention

* Records are append-only JSONL, hash-chained (`prev_hash` + canonical-JSON sha256).
* Export is permission-checked (`export_audit`) and redacted to an allow-list —
  reasons, before/after payloads and any secret-like content never leave the process.
* Retention window: 365 days (`RETENTION_DAYS`); records outside it are eligible
  for deletion by the trusted service (deletion is a control-plane operation and is
  itself recorded as a new chain entry naming the deleted range).

## SSO / SCIM — control-plane capabilities, not local features

Single sign-on and lifecycle provisioning are **not enforceable from the desktop
client** and Apsis does not pretend otherwise. When an organization uses SSO/SCIM,
the trusted control plane should:

* resolve identities from the IdP (SAML/OIDC) before issuing any role assertion;
* deprovision roles automatically on SCIM `Users.Delete`/deactivation;
* require IdP-authenticated sessions for every privileged action.

The standalone GitHub Action and Console keep working without a control plane:
deterministic checks, local policy files and read-only review remain available;
only the privileged actions above are unavailable in that mode.

## CLI surface (implemented)

* `apsis audit-export [--as ACTOR[:ROLE]]` — redacted export (allow-listed fields only). When
  `PRBOT_RBAC_ENFORCE=1`, an `--as ACTOR[:ROLE]` assertion is required and must come from the
  trusted control plane: the wrapper sets `APSIS_ASSERTION_SOURCE=trusted-service` after
  server-side identity/role checks. A local CLI assertion (`local-cli`) fails closed, and a role
  without `export_audit` (e.g. viewer) is refused even with a trusted source. Without the
  enforcement flag, standalone stays usable: the export is redacted but logged as not
  role-checked.
* `apsis audit-verify --rbac-log PATH [--events-log PATH]` — verifies the RBAC hash chain
  (mutation/deletion/reorder/forge detection) and re-parses + validates the review event JSONL;
  exits non-zero on any break.
* Review events carry the policy revision that judged them (`policy` field via the runner, ties
  into issue #53's revision pinning); privileged RBAC actions ride the chained audit log with
  actor + role + revision recorded per record.