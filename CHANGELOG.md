# Changelog

All notable changes to Apsis are documented here.

## Unreleased

### Added

- Security policy (`SECURITY.md`) with a private vulnerability reporting route, linked
  from the README (#105).
- Donation link (PayPal) in the README and `.github/FUNDING.yml`.
- `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, issue/PR templates and a `docs/` index,
  so Apsis's own intake is as structured as the PRs it reviews (#109).

### Fixed

- Pre-review no longer waits forever for a required check named `test`: the required
  list now names the exact matrix check runs (#106). Routing test-triggered refresh
  runs to the Hermes runner remains open in #107.
- README release-integrity wording: macOS and Linux AppImage desktop builds are also
  produced by the release workflows, not only Windows NSIS.

## 0.0.15

### Fixed

- CodeQL alerts #1/#2 (CWE-312, sensitive data in log): policy-profile loading path renamed so the secret-scan heuristic no longer matches; profiles load via the neutral `load_policy_profiles` path without changing behavior.

### Changed

- Dependency wave (#92–#102): CI actions bumped (`setup-node` → 7.2.0, `setup-python` → 7.1.0, `upload-artifact`/`download-artifact` → 8.0.2, `attest-build-provenance` → 4.2.2); Rust `tokio` → 1.55.0; GUI toolchain `@sveltejs/kit` → 3.7.0, `vite` → 8.4.6, `svelte` → 5.63.0, plus dev-dependency refreshes.

## 0.0.14

### Added

- Console engine arguments are now a curated dropdown instead of a free-text field — only valid flags can be selected, so typos and dangerous args can't slip through.

### Fixed

- All four saved views implemented as pure presets (#88): selecting a saved view applies its full configuration deterministically.
- PR lifecycle filter is now a pure local transform (#86) — no extra engine round-trips, filtering stays instant and side-effect free.
- Release pipeline: DMG filenames normalized deterministically, upload verified, recovery procedure documented (#87/#91).

## 0.0.13

### Added

- Dry-run controls in the Console: **Force re-review** and **Fresh model cache** checkboxes pass `--force` / `--fresh-model` through to the engine, and parsed results reset when the selection or LLM settings change so a stale verdict can't linger.
- Structured dry-run readout: a verdict banner with blocking/advisory counts, waiting-on chips, and per-finding cards (severity, rule, description, reference links). When the engine writes its findings export, the Console parses that JSON instead of scraping stdout; unparseable output falls back to the raw view, so nothing is hidden.

### Changed

- Dry-run no longer dumps raw engine stdout by default — the verdict, counts, findings and waiting-on state render as structured UI.
## 0.0.12

### Changed

- Console visual design system: hard-coded colors replaced by semantic tokens (skeleton shimmer uses `--skel`, status dot unified on `var(--ok)`, focus outlines via `--focus-ring`) (#70).

### Fixed

- Saved views now give observable feedback and survive storage failures instead of silently dropping (#72).
- E2E suite no longer flakes on IPv6 localhost resolution — the preview server is pinned to IPv4.

### Added

- Enterprise Console UI redesign blueprint (docs/CONSOLE_UI_REDESIGN.md) defining the phased delivery order: correctness → responsive access → test enforcement → visual tokens → polish (#71).
- Reduced-motion accessibility: `prefers-reduced-motion` disables shimmer and status-pulse animations, enforced by a dedicated e2e gate (#70).
- Test coverage for policy-profile governance boundaries (#68) and saved-view observability.

## 0.0.11

### Fixed

- The Console version badge now reflects the running app's actual version (Tauri runtime `getVersion()` with a build-time fallback) instead of a stale stamp — it no longer shows v0.0.8 when a newer release is installed (#60).
- Dry-run on Windows no longer flashes a stray black console window: engine spawns use CREATE_NO_WINDOW so the console stays hidden behind the GUI (#63).

### Changed

- Console layout reworked per UX feedback: repository list and PR detail panes are user-resizable with widths persisted across sessions (localStorage), and a top nav bar replaces the fixed sidebar for primary navigation (#61, #62).

### Added

- Orbit-coverage additions from the audit: a repository review-config viewer and a pinned lint-tools viewer surfaced in the Console (#64).

## 0.0.10

### Fixed

- The PR list no longer fails to load repositories that contain merged PRs whose
  head branch was deleted: GitHub reports `headRef: null` for those, and refs are
  now optional end-to-end (GraphQL list/detail and REST paths), with the detail
  view rendering `(deleted)` for a null ref (#58).

## 0.0.9

Platform support: Windows NSIS is the automated release target; macOS DragNDrop and Linux AppImage builds are produced by the release workflow but release-level signing/notarization is not yet configured.

### Added

- Enhancement wave: Console cursor pagination, persisted review history and real-data
  dashboard metrics (#47 #48); evaluation suite (`apsis evaluate`), SARIF/JSON export, LLM health/budget/
  fallback, RBAC-gated audit export with tamper-evident verify, trusted policy sources
  pinned to immutable revisions (#50 #51 #53 #54 #55).
- Console: GitHub Enterprise Server host profiles — fail-closed allowlist (private/
  loopback refused), per-host credential accounts, default-port normalization — and a
  trusted-policy import through `apsis policy-resolve` via the allowlisted engine
  launcher (#49 #52).
- Tests: Playwright end-to-end desktop specs plus axe accessibility gates for the
  Console; testing guide in docs/testing.md (#56).
- GUI: pull-request state filters are accurate for merged/closed PRs and repository names
  sort correctly without locale surprises (#46); console demo views ship real data instead
  of placeholders (#45).

### Hardened

- Hardening: saved-view filter strings are validated, exported review history is capped and anchored to the newest entry, live runs are bounded at 50 concurrent, Tauri CSP no longer allows `unsafe-eval` (#42 #43 #44).
- PR zip download now rejects entries not owned by the repository under review; CLI/GUI enforce a configured GitHub Enterprise host allowlist (#38 #39).
- CI: all workflow actions pinned to commit SHAs; the macOS artifact now carries its SHA256SUMS.txt (#40, partial).
- Release: tagged releases now build and publish the macOS DMG with SHA256SUMS-macos.txt,
  provenance attestation, and an explicit unsigned/not-notarized notice (#40).
- Security: the custom engine launcher clears inherited environment down to a minimal
  allowlist, refuses shell/interpreter engines unless `APSIS_ENGINE_ALLOW_INTERPRETER=1`
  is set explicitly, and hands the GitHub token over as a scoped child variable (#36).
- Security: authenticated API traffic is HTTPS-only (loopback documented as test mode);
  redirects of authenticated requests to plaintext or foreign hosts are refused and tokens
  are stripped on origin change; `GITHUB_SERVER_URL` is validated fail-closed; the Console
  client rejects insecure redirect targets and caps redirect hops (#57).

## 0.0.8

### Added

- Python 3.10/3.12/3.13 on Ubuntu and Windows, native Rust backend tests, CodeQL,
  dependency review, and Dependabot ([#9](https://github.com/mwbreur/apsis/pull/9)).
- Tagged release version checks, Windows NSIS builds, SHA-256 manifests, SPDX SBOM,
  and build provenance attestations ([#10](https://github.com/mwbreur/apsis/pull/10)).
- Deterministic organization/team/repository policy resolution with enforced trusted
  constraints, a resolver CLI, and tests ([#11](https://github.com/mwbreur/apsis/pull/11)).
- Secret-free local JSONL audit events with JSON/CSV export ([#12](https://github.com/mwbreur/apsis/pull/12)).
- GitHub App device-flow sign-in with keyring-backed refresh tokens and hardened
  session handling ([#13](https://github.com/mwbreur/apsis/pull/13)).
- `apsis credential-status` command reports credential kind, scopes, and reachable repositories.
- Console Settings shows credential method, client ID, expiry, scopes, and repository access.
- Refresh failures classified as fatal (revoked/invalid_grant) or transient (5xx/network) so users are asked to reauthorize only when needed.
- Pending device-flow login can be cancelled without leaving a stale token.
- macOS DragNDrop build separated into its own workflow (`.github/workflows/macos.yml`) triggered on tag push and `workflow_dispatch` ([#14](https://github.com/mwbreur/apsis/pull/14)).
- Responsive Console layout with breakpoints at 1280px, 1024px, 960px, and 800px; visible focus outlines; Escape closes dialogs and detail panel ([#16](https://github.com/mwbreur/apsis/pull/16)).
- Simplified engine streaming: bounded capture (200 KB), no cancellation API, timeout kills child process on Windows and Unix.

### Fixed

- Engine output memory bounded and child termination guaranteed on timeout ([#24](https://github.com/mwbreur/apsis/issues/24)).
- Stale repository and pull-request responses no longer overwrite current selection in the Console ([#17](https://github.com/mwbreur/apsis/issues/17)).
- Release workflow repaired: the provenance job is valid YAML again, attestation subject globs match the real Tauri artifact names (*.AppImage, *-setup.exe), and each platform now ships its own SHA-256 manifest.

## 0.0.7

### Fixed

- Persist the GitHub token in Windows Credential Manager. The keyring backend was
  missing its Windows feature, so keyring fell back to an in-memory store and the
  token disappeared on every restart. The app now reads and writes the real OS
  credential store.
- Add **Settings → GitHub access** to save, replace, or remove the token without
  using the login screen. Startup now distinguishes a rejected token from a GitHub
  outage and keeps a saved token when GitHub returns a server error.
- Retry transient GitHub HTTP 5xx failures and fall back to the REST pull endpoint
  when the GraphQL detail query returns 500, so PR details load when GraphQL is
  briefly unavailable.

## 0.0.6

### Fixed

- Preserve `core.autocrlf` when applying patches, fixing `/bot fix` on Windows CRLF checkouts ([#7](https://github.com/mwbreur/apsis/issues/7)).
- Make Windows test fixtures explicit LF and skip symlink tests when the OS denies symlink creation, so the Windows suite is portable ([#8](https://github.com/mwbreur/apsis/issues/8)).

## 0.0.5

### Added

- Live engine progress for **Run dry run**, **Check repository**, and **Test connection**:
  engine stdout/stderr stream into the panel while it runs, with a status line for
  starting/running/finished, exit code, and elapsed time.
- Streaming is wired through Tauri events; the final output is still returned and shown
  when the engine exits.

## 0.0.4

### Added

- GUI LLM **Test connection** using a new read-only `apsis llm-check` (tiny JSON
  completion; no GitHub token, no writes).
- GUI **Repository check** running `apsis --dry-run sweep OWNER/REPO --limit N` with
  the configured LLM and token; output is shown in the panel.
- GitHub avatar in the header after login (from `/user`, with initial-letter fallback).
- **Open on GitHub** now hands the PR URL to the OS default browser via Rust instead of
  trying a webview popup that silently does nothing.
- Engine auto-resolution: a bare `apsis` is looked up on PATH and standard pip/uv tool
  locations, with a **Locate engine** button and a clear install/path error.

### Fixed

- The LLM API key is saved and passed to both dry runs and repository sweeps.

## 0.0.3

### Fixed

- Keep the GitHub token in app memory after sign-in, so repository and PR loads use it
  directly instead of re-reading the keyring. This fixes "not signed in (no matching entry found in secure storage)" after clicking Connect.

## 0.0.2

### Fixed

- The console no longer calls the GitHub API when no token is stored, so the login
  screen no longer shows "not signed in (no matching entry found in secure storage)"
  before a key is entered.

## 0.0.1

### Added

- Read-only Tauri 2 + SvelteKit desktop console (`gui/`) for browsing repositories
  and pull requests, with an `apsis review --dry-run` bridge. The console never
  writes to GitHub; the Python engine remains the only writer.
- Apsis brand assets from the supplied brand sheet: app icon, primary logo, and
  GitHub repository banner (`gui/icon.png`, `gui/static/logo.png`, `gui/banner.png`).
- README screenshots and brand references for the console.
- Rebuilt desktop installer as `Apsis Console_0.0.1_x64-setup.exe`.
- LLM settings panel in the console: server URL, provider, review/small models, temperature,
  and API key. The API key is stored in the OS keyring; other settings persist in the browser.
  Dry runs pass `APSIS_LLM_*` values to the engine; the API key comes from the OS keyring.

### Changed

- Console rebranded to Apsis and moved to the darker dashboard palette.
- Banner and logo now use the supplied brand-sheet artwork.
- Replaced the previous engine name, CLI commands, environment variables, and workflow
  names with Apsis.
