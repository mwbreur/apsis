# Apsis documentation

The [main README](../README.md) is the user-facing overview: what Apsis does,
how to try it locally, and how to install it on a repository. This folder holds
the deeper project documents.

## Project state

- [Roadmap](ROADMAP.md) — longer-term priorities, known product gaps and the
  release checklist.
- [Known issues](KNOWN_ISSUES.md) — what has been verified, which integration
  checks remain, and the design limits to keep in mind.
- [Changelog](../CHANGELOG.md) — version-by-version changes. Check the GitHub
  Releases page separately for what has actually been published.

## Contributing and internals

- [Contributing](../CONTRIBUTING.md) — setup, checks and the pull-request flow.
- [AGENTS.md](../AGENTS.md) — repository layout and the safety rules every
  change must keep.
- [Testing guide](testing.md) — the desktop console's frontend test layers.
- [Console README](../gui/README.md) — running and authenticating the desktop
  console.

## Design and security notes

- [Trusted administration, RBAC and audit](security-rbac.md) — threat model
  and control-plane design.
- [Console UI redesign blueprint](CONSOLE_UI_REDESIGN.md) — phased delivery
  order for the console interface.
- [Release recovery guide](release-recovery.md) — recovering a release
  workflow that fails partway, especially a missing macOS DMG.
- Feature proposals: [auditable review history](feature-proposals/auditable-review-history.md),
  [central policy management](feature-proposals/central-policy-management.md),
  [GitHub App console auth](feature-proposals/github-app-console-auth.md),
  [signed release engineering](feature-proposals/signed-release-engineering.md).

Design documents are engineering records, not promises that every proposed
capability is implemented. Confirm current behaviour in the README and the
open issues before relying on a roadmap item.

## Security and support

- [Security policy](../SECURITY.md) — private vulnerability reporting and
  safe-testing guidance.
- Questions and ideas: open a GitHub issue. Apsis is free and open source;
  optional donations are linked from the README's Support section.
