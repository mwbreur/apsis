# Security Policy

Apsis reviews GitHub pull requests and can interact with repository content,
CI output, GitHub APIs, configured LLM providers, and optional write-capable
review actions. Its privileged workflow boundaries and credentials are
security-sensitive.

## Supported versions

Please report issues against the latest published release or the latest
commit on the default branch. Older versions may not receive fixes.

## Reporting a vulnerability

Report suspected vulnerabilities privately through
[GitHub Private Vulnerability Reporting](https://github.com/mwbreur/apsis/security/advisories/new).

Do not publish exploit details, GitHub tokens, provider keys, private
repository names, or sensitive CI logs in public issues. If private reporting
is unavailable, open an issue asking for a private channel without technical
details.

Include the affected version/commit, deployment mode, workflow configuration
with secrets removed, affected trust boundary, reproduction steps, expected
and actual behaviour, and impact.

## Safe testing

- Use a disposable test repository and test credentials.
- Do not test against repositories or accounts you do not own or have
  explicit permission to assess.
- Treat pull-request content, CI logs, model output, and external policies as
  untrusted input.
- Do not expose GitHub tokens, LLM provider keys, or privileged workflow
  credentials in logs, prompts, artifacts, or reports.
- Report any bypass of dry-run/read-only controls, untrusted-to-privileged
  workflow boundary, policy enforcement, or repository write permissions.

## Response

This is an independently maintained project with best-effort response. There
is no bug-bounty programme or guaranteed response time. Valid reports will be
acknowledged when practical and disclosure coordinated after a fix or
mitigation is available.