# Central policy profiles: resolver implementation

Apsis includes a deterministic, local-first resolver for organization, team and repository policy profiles. This is the first functional slice of central policy management; it does not require a hosted control plane.

## Profile format

```yaml
version: 1
settings:
  checks:
    lint:
      enabled: true
      severity: blocking
constraints:
  required:
    checks:
      ci:
        severity: blocking
  forbidden_overrides:
    - checks.ci.required
```

Resolution order is organization, optional team, then repository settings. Trusted organization and team constraints are applied after repository settings, so required values cannot be weakened by a repository profile. A forbidden override causes resolution to fail rather than being silently ignored.

## CLI

```bash
apsis policy-resolve --organization org-policy.yml --team team-policy.yml --repository .github/prereview.yml --json
```

The output contains the effective Apsis configuration and a dotted-path source map. Existing `.github/prereview.yml` behavior is unchanged unless this command is explicitly used.

## Trust boundary and remaining work

Profile files must come from an administrator-controlled checkout or another trusted source. Never load organization/team policy from the pull request head. Remote GitHub App-backed policy distribution, approval workflows, drift scans and the console management UI remain follow-up work.
