# Apsis Console

![Apsis Console banner](banner.png)

A read-only desktop console for GitHub repositories, intended as the front end for
Orbit (this repo's pull-request pre-review bot). It lists repositories and open pull
requests, shows CI/check state, and opens a PR detail view.

The app does **not** write to GitHub. No comments, labels, statuses, or commits. The
Python `orbit` engine remains the only writer; the console can run
`orbit review --dry-run` and show exactly what would be posted.

## Design

The interface uses the dashboard palette: `#0b1020` canvas, `#121a28` panels,
`#223044` borders, `#e6e9ef` text, and `#27c6f3` / `#429bf4` cyan-blue accents.

![Primary logo](static/logo.png)

![App icon](icon.png)

![Brand sheet](brand/brand-sheet.jpg)

`icon.png` is the 1024×1024 app icon extracted from the brand sheet,
`static/logo.png` is the primary Apsis logo, and `banner.png` is the GitHub
repository banner from the bottom of the sheet. Source crops are in `brand/`
(`icon-src.png`, `primary-logo.png`, `banner-src.png`).

## Stack

- Tauri 2 (Rust core + system webview)
- SvelteKit 3 / Svelte 5 / TypeScript, adapter-static (SPA)
- GitHub REST/GraphQL in Rust, token stored in the OS keychain (`orbit-console` / `github`)

## Run

```bash
npm install
npm run dev        # web app at http://localhost:5173 (demo mode outside Tauri)
npm run build      # static build in build/
npm run check      # svelte-check
npm run tauri dev  # desktop window (requires Rust + WebView2)
```

Outside Tauri the app runs in demo mode with synthetic data, so the UI can be
inspected without credentials. Inside Tauri it reads the token from the OS keychain.

## Authentication

Create a fine-grained GitHub token, restrict it to the repositories you want to read,
and grant read-only access to at least:

- Metadata (read) — mandatory
- Contents (read)
- Pull requests (read)
- Issues (read)
- Checks (read)
- Commit statuses (read)
- Actions metadata (read)

No write permissions are needed for this spike. The token is never sent to the
webview; Rust loads it from the keyring for each request.

## Layout

```
src/lib/api.ts         typed command wrappers
src/lib/app.svelte.ts  app state (demo vs. Tauri)
src/routes/+page.svelte  single-screen console
src-tauri/src/github.rs  GitHub GraphQL/REST client (read-only)
src-tauri/src/auth.rs    OS keyring
src-tauri/tests/         real-API integration test (GITHUB_TOKEN)
```

## Real-API test

```bash
GITHUB_TOKEN=$(gh auth token) cargo test --manifest-path src-tauri/Cargo.toml \
  --test github_read -- --nocapture
```

The test uses `tauri-apps/tauri` for the detail path because `apsis` currently has no
open pull requests; it also checks that `mwbreur/apsis` and `mwbreur/ValkyrieSSH`
appear in the repository list. Verified: repositories list, PR list, PR detail, check
runs and their source.

## Verified in this spike

- `npm run check` — 0 errors, 0 warnings
- `npm run build` — static build in `build/`
- `cargo test` — 6 unit tests (mergeable mapping, check summary, dry-run argv,
  engine token/argv execution) plus the live API test
- `cargo test --test github_read` — passes against the real GitHub API
- Demo UI: 3 repositories, 4 PRs for `apsis`, 2 for `ValkyrieSSH`; selecting a PR
  renders the detail panel (header, metadata, checks, runs, description, labels)
- Demo dry run: the panel shows the engine output without invoking it; real mode invokes the engine
- 1400×1000 layout: 282px repo rail + 728px PR list + 390px detail, no overlap
  (the detail pane is hidden below 1100px by design)

## Dry run (engine bridge)

The Dry run panel in a PR detail invokes the local engine:

```
orbit --dry-run review OWNER/REPO NUMBER
```

with optional `--workspace PATH` before the subcommand. The token is read from the OS
keyring in Rust and passed to the child via `GITHUB_TOKEN` in the environment — never
argv and never the webview. `--dry-run` makes the engine log writes instead of performing them.

- Engine/args: set `orbit`, or `uv` with args `run orbit` if the CLI is not on PATH.
- Workspace: optional. With a clean clone of the base repo, the engine can run the repo's
  linters and show full analysis. Without one, deterministic checks still run and the result
  is typically "waiting for lint results".
- Limits: 10-minute timeout, 200k chars per stream, exit code/stdout/stderr displayed.
- This is still read-only from the app's perspective: the app has no write commands. The
  engine is the only writer and only runs when you press "Run dry run" with `--dry-run`.

## Real-world test checklist

1. Install the NSIS build (or run `src-tauri/target/release/orbit-console.exe`).
2. Connect with a fine-grained PAT scoped read-only to the repositories you want
   (Metadata, Contents, Pull requests, Issues, Checks, Commit statuses, Actions metadata).
3. Select a repository with an open PR and open it.
4. Set Engine to `orbit` (or the full path from `where orbit`); leave args empty.
   If the engine is not on PATH, the dry run reports "could not start engine".
5. Click **Run dry run**. Expected: engine stdout with the dry-run summary/status and
   exit code 0. The app must not post comments, labels, or statuses.
6. For lint analysis, set Workspace to a clean clone of the base repo. Without it,
   the engine typically reports "waiting for lint results".
7. On GitHub, confirm the PR has no new bot comment, status, or label from this run.

This build is read-only: there are no recheck/dispute/resolve/fix commands yet. It is
ready for testing the read-only console and the dry-run bridge, not for automated fixes.

## Next (not implemented)

1. Write actions through the engine, with engine-side authorization and serialization per
   PR: recheck, dispute, resolve, ignore, ready, then fix/commit only after the push-token
   path is tested.
2. Structured engine output (`orbit review --json`) or a small `orbitd`, plus SQLite history
   per head SHA and a backlog/sweep view.
