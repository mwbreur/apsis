# Contributing to Apsis

Thanks for your interest. Apsis is a small, independently maintained hobby
project; contributions are welcome, and review happens in spare time, so it
can take a while. A small, focused pull request with passing tests is the
fastest way through.

Everyone taking part is expected to follow the
[Code of Conduct](CODE_OF_CONDUCT.md).

## Before you start

- **Questions and ideas:** open a GitHub issue. There is no separate chat or
  forum to keep up with, and an issue keeps the answer findable for the next
  person.
- **Bugs:** use the bug report form. Redact tokens, provider keys and private
  repository names from logs and screenshots — never paste a real
  `GITHUB_TOKEN`, `APSIS_*` secret or LLM API key.
- **Security problems:** do not open a public issue. Follow
  [SECURITY.md](SECURITY.md) and report privately.
- **Bigger changes:** open an issue first so we do not both build the same
  thing. [docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md) lists open work and
  [docs/ROADMAP.md](docs/ROADMAP.md) the longer-term direction.

## Development setup

You need Python 3.10 or newer. The engine has only two runtime dependencies
(`pyyaml`, `certifi`); please keep it that way unless there is a strong reason.

```bash
git clone https://github.com/mwbreur/apsis.git
cd apsis
python3 -m venv .venv
source .venv/bin/activate        # Windows: .venv\Scripts\activate
python -m pip install -e ".[dev]" ruff
```

## Checks

CI runs the same commands (`.github/workflows/test.yml`, Python 3.10/3.12/3.13
on Ubuntu and Windows):

```bash
python -m pytest -q          # all tests, offline — they never touch the network
ruff check prbot tests       # lint (rules in pyproject.toml)
```

Tests that need ruff skip themselves when it is not on `PATH`; with the venv
activated it is. When you add a GitHub API call, add it to the fake in
`tests/fakes.py` **and** add a test that drives the real method with a stubbed
`request()` — see [AGENTS.md](AGENTS.md) for why.

Try a change against a real repository read-only before opening a PR:

```bash
apsis --dry-run review OWNER/REPO 123
```

### Desktop console (gui/)

The console is a Tauri 2 + SvelteKit app in `gui/`; see
[gui/README.md](gui/README.md) and [docs/testing.md](docs/testing.md).

```bash
cd gui
npm install
npm run check    # svelte-check + TypeScript
npm test         # vitest unit tests
```

## Safety rules

Apsis runs on public repositories that take pull requests from strangers, so
some rules are load-bearing. [AGENTS.md](AGENTS.md) lists them in full; in
short: PR code never runs in the privileged job, analysis results are
untrusted data, tools are chosen from the base branch, only the bot's own
summary comment holds state, credentials never appear in arguments or logs,
maintainer commands check repository permission through the API, and anything
uncertain fails closed. A change that weakens one of these needs a very good
reason and tests that prove the boundary still holds.

## Pull requests

1. Fork the repository and create a branch from `main`.
2. Make the change, with tests. Nothing is hardcoded per repository: new
   behaviour gets a default in `prbot/config.py` and can be overridden in
   `.github/prereview.yml`.
3. Run `python -m pytest -q` and `ruff check prbot tests` (plus the GUI checks
   if you touched `gui/`).
4. Add a `CHANGELOG.md` entry under **Unreleased**, and update the README or
   docs if the change is user-visible.
5. Open the PR against `main` and fill in the template: what problem it
   solves, what it does, and how you verified it.

Apsis will pre-review its own PRs, including yours. Its findings are
advisory for a human maintainer, who makes the final call.
