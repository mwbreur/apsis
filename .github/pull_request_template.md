## Summary

<!-- What does this change and why? Link the issue it fixes, e.g. Fixes #123. -->

## Tests

<!-- Exact commands run and their result, e.g.
.venv/bin/python -m pytest -q
.venv/bin/ruff check prbot tests --select F,E9,B
Say plainly what was NOT verified. -->

## Safety boundary checklist

- [ ] PR code still never runs in the privileged job (`prbot event` runs no tools/builds on PR code)
- [ ] Analysis results are still treated as untrusted (`load_analysis` checks repo/PR/head)
- [ ] Tools/versions are still chosen from the base branch
- [ ] Non-bot text posted by the bot still goes through `commenter.clean()`
- [ ] No credentials in argv, logs or `.git/config`
- [ ] Fail-closed behaviour kept (missing results stay pending, never silently pass)
- [ ] No secrets, tokens or real credentials in code, tests or this PR description
