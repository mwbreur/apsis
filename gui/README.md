# Apsis Console

![Apsis Console banner](banner.png)

A read-only desktop console for GitHub repositories, intended as the front end for
Apsis (this repo's pull-request pre-review bot). It lists repositories and open pull
requests, shows CI/check state, and opens a PR detail view. It can also run a
repository-wide LLM-backed sweep.

The app does **not** write to GitHub. No comments, labels, statuses, or commits. The
Python `apsis` engine remains the only writer; the console can run
`apsis review --dry-run` or `apsis sweep --dry-run` and show exactly what would happen.

## Design

The interface uses the dashboard palette: `#0b1020` canvas, `#121a28` panels,
`#223044` borders, `#e6e9ef` text, and `#27c6f3` / `#429bf4` cyan-blue accents.

![Primary logo](static/logo.png)

![App icon](icon.png)

![Brand sheet](brand/brand-sheet.jpg)

`icon.png` is the 1024×1024 app icon from the supplied brand sheet,
`static/logo.png` is the primary Apsis logo, and `banner.png` is the GitHub
repository banner from the bottom of the sheet. Source crops are in `brand/`
(`icon-src.png`, `primary-logo.png`, `banner-src.png`).

## Stack

- Tauri 2 (Rust core + system webview)
- SvelteKit 3 / Svelte 5 / TypeScript, adapter-static (SPA)
- GitHub REST/GraphQL in Rust, token stored in the OS keychain (`apsis-console` / `github`)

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
- `cargo test` — 9 unit tests (mergeable mapping, check summary, dry-run/sweep argv,
  engine token/argv/LLM environment execution, llm-check argv) plus the live API test
- `cargo test --test github_read` — passes against the real GitHub API
- Demo UI: 3 repositories, 4 PRs for `apsis`, 2 for `ValkyrieSSH`; selecting a PR
  renders the detail panel (header, metadata, checks, runs, description, labels)
- Demo dry run: the panel shows the engine output without invoking it; real mode invokes the engine
- 1400×1000 layout: 238px repo rail + fluid PR list + 360px detail, no overlap
  (the detail pane is hidden below 1100px by design)

## Dry run (engine bridge)

The Dry run panel in a PR detail invokes the local engine:

```
apsis --dry-run review OWNER/REPO NUMBER
```

with optional `--workspace PATH` before the subcommand. The token is read from the OS
keyring in Rust and passed to the child via `GITHUB_TOKEN` in the environment — never
argv and never the webview. `--dry-run` makes the engine log writes instead of performing them.

- Engine/args: set `apsis`, or `uv` with args `run apsis` if the CLI is not on PATH.
  A bare `apsis` is also looked up in standard pip/uv tool locations; if it cannot be
  found, click **Locate engine** or paste the full path to `apsis.exe`.
- Workspace: optional. With a clean clone of the base repo, the engine can run the repo's
  linters and show full analysis. Without one, deterministic checks still run and the result
  is typically "waiting for lint results".
- Limits: 10-minute timeout, 200k chars per stream, exit code/stdout/stderr displayed.
- This is still read-only from the app's perspective: the app has no write commands. The
  engine is the only writer and only runs when you press "Run dry run" with `--dry-run`.

### Settings in the UI

**Settings** in the header covers GitHub access and AI settings. GitHub access saves,
replaces, or removes the token in Windows Credential Manager under
`apsis-console` / `github`; leave the token blank to keep the saved token, or use
**Remove saved token**. A token saved under the older `orbit-console` service is also
read once and migrated when you sign in again.

**AI settings** is global and applies to every dry run, repository check and
connection test. It is no longer per-PR:


- **Server URL** — OpenAI-compatible endpoint (for example `http://localhost:8000/v1`).
- **Provider** — leave blank to use the repository's `.github/prereview.yml` (or the engine's
  auto detection), or choose `auto`, `hermes`, `openai-compatible`, `anthropic`, or `none`.
- **Review model / Small model** — optional; blank falls back to the repo config or provider defaults.
- **Temperature** — optional; blank uses the repo config/default.
- **API key** — optional. It is stored in the OS keyring under
  `apsis-console` / `llm-api-key`, never in localStorage. The input clears after saving;
  leave it blank to reuse the saved key, or use **Remove saved key**.

Settings (server URL, provider, models, temperature) are saved in the browser's
localStorage so they persist between launches. The engine receives non-secret settings as
`APSIS_LLM_BASE_URL`, `APSIS_LLM_PROVIDER`, `APSIS_LLM_REVIEW_MODEL`,
`APSIS_LLM_SMALL_MODEL`, and `APSIS_LLM_TEMPERATURE`; the key is passed only as
`APSIS_LLM_API_KEY` (and `ANTHROPIC_API_KEY` for Anthropic) for the child process. Blank
fields do not override the repo config. The engine still runs with `--dry-run`, so no
comments, labels, statuses, or commits are written.

### Fixing PRs

The console remains read-only. Actual fixes are applied by the engine when it has a push token
and a checkout:

- `/bot fix` in a PR (author/maintainer) asks for deterministic lint fixes and, when a model is
  configured, model-generated fixes in the same commit.
- `autofix.llm_fix: true` in the repository config enables automatic model fixes in commit mode.
- The model patch is parsed and filtered to lines the PR added before `git apply`; a patch that
  touches pre-existing code is rejected and the findings stay as review feedback.

Set `APSIS_PUSH_TOKEN` to a GitHub App/fine-grained token with contents + pull-requests write
(for fork PRs, the fork must allow maintainer edits). In comment-only repositories `/bot fix`
does not commit; it reports that the repo is comment-only.

### LLM connection test and repository check

**Test connection** runs a read-only `apsis llm-check` with the same server URL, provider,
models, temperature and API key. It sends one tiny JSON completion, so it verifies
connectivity, auth, and that the model responds without reviewing code. It needs no
GitHub token and writes nothing.

**Check repository** runs `apsis --dry-run sweep OWNER/REPO --limit N` (default limit 20,
max 100) with the same LLM settings and token. It reviews open pull requests and prints
the engine's report in the panel; it does not post comments, labels, statuses, or commits.
Set **Workspace clone** to a clean base-repo checkout if you want linters to run; without
one, results are typically "waiting for lint results".

The header avatar is loaded from GitHub's `/user` endpoint after login and falls back to
the first letter of the login if the URL is unavailable.

### Live engine progress

**Run dry run**, **Check repository**, and **Test connection** stream the child
process's stdout/stderr into the panel while it runs. The status line shows
`Starting engine…`, `Running engine…`, then `Finished · exit N · Xs` (or an error).
This makes a slow LLM/review visible instead of looking frozen; the final combined
output is retained and shown when the run finishes.

**Open on GitHub** hands the URL to the OS default browser through Rust (`opener`), so it
is not swallowed by the webview's popup blocker. It accepts only `http`/`https` URLs.

## Real-world test checklist

1. Install the NSIS build (or run `src-tauri/target/release/apsis-console.exe`).
2. Connect with a fine-grained PAT scoped read-only to the repositories you want
   (Metadata, Contents, Pull requests, Issues, Checks, Commit statuses, Actions metadata).
3. Select a repository with an open PR and open it.
4. Set Engine to `apsis` (or the full path from `where apsis`); leave args empty.
   If the engine is not on PATH, the dry run reports "could not start engine".
5. Click **Test connection** with your LLM settings. Expected: `LLM connection OK`
   and exit code 0; no GitHub token is used.
6. Click **Check repository** for a selected repo. Expected: engine stdout from
   `apsis --dry-run sweep` and exit code 0 (or a per-PR error visible in the output).
7. Click **Run dry run** on a PR if you want a single-PR review. Expected: engine
   stdout with the dry-run summary/status and exit code 0.
8. On GitHub, confirm the PR/repo has no new bot comment, status, or label from any run.

This build is read-only: there are no recheck/dispute/resolve/fix commands yet. It is
ready for testing the read-only console and the dry-run bridge, not for automated fixes.

## Next (not implemented)

1. Write actions through the engine, with engine-side authorization and serialization per
   PR: recheck, dispute, resolve, ignore, ready, then fix/commit only after the push-token
   path is tested.
2. Structured engine output (`apsis review --json`) or a small `apsisd`, plus SQLite history
   per head SHA and a structured backlog view (the repository check currently shows the
   engine's sweep text output).


## GitHub App sign-in (device flow)

The desktop Console can sign in with a GitHub App user authorization flow instead of a personal access token.
To use it, create a GitHub App for your organization or account, enable **Device flow**, and configure the read-only repository permissions shown on the Console login screen (Metadata, Contents, Pull requests, Issues, Checks, Commit statuses and Actions metadata: read). Do not grant write or administration permissions for the read-only Console.

Paste the App's **Client ID** (not its App ID and never its private key) into the GitHub App sign-in field. The Console opens GitHub's device authorization page, displays a one-time user code, and polls the authorization endpoint at GitHub's returned interval. The access token and rotating refresh token are stored in the OS keyring; the device code remains in Rust process memory and is never exposed to the webview. Expiring access tokens are refreshed automatically. The Console does not need or accept the App private key.

Device flow must be enabled in the GitHub App registration before sign-in can work. Each Console installation can use its own App Client ID; the project does not ship a shared client ID.
