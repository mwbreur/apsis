## Problem

<!-- What is broken or missing? Link the issue if there is one. -->

## Solution

<!-- What does this change do, and why this approach? -->

## Test plan

<!-- Commands run and their results, or "CI only" with the reason. -->

## Checklist

- [ ] All tests pass (`python -m pytest -q`)
- [ ] Lint is clean (`ruff check prbot tests`)
- [ ] GUI touched: `npm run check` and `npm test` in `gui/` pass
- [ ] Relevant tests added (new checks, config options, API calls — including the fake in `tests/fakes.py`)
- [ ] CHANGELOG entry added under Unreleased
- [ ] README / docs updated if the change is user-visible
- [ ] No secrets, tokens, private repository names or personal data in code, tests, logs or screenshots
- [ ] Safety rules in AGENTS.md still hold (PR code never runs privileged, untrusted data stays untrusted, fail closed)
