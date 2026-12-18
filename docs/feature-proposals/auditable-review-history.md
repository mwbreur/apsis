# Auditable review history: local event log

Apsis can append a minimal, secret-free record for each CLI review to a local JSON Lines file. Records include a unique event/run ID, timestamp, repository, pull-request number, current head SHA when GitHub can be queried, Apsis version, outcome, finding counts and whether fixes were pushed.

## Record reviews

```bash
apsis review OWNER/REPO 123 --audit-log ./audit/reviews.jsonl
apsis sweep OWNER/REPO --limit 50 --audit-log ./audit/reviews.jsonl
```

The file is created with owner-only permissions on POSIX systems. The event schema is allow-listed: tokens, diffs, prompts and comment bodies are not recorded.

## Export

```bash
apsis audit-export ./audit/reviews.jsonl ./audit/reviews.csv --format csv
apsis audit-export ./audit/reviews.jsonl ./audit/reviews.json --format json
```

## Scope and limitations

This is a local CLI audit trail, not a centralized multi-user audit service. It does not yet provide cross-organization search, tamper-evident remote storage, retention automation, policy-change events or a Console history view. Protect and back up the log according to your organization's retention policy; append-only file handling is not a cryptographic immutability guarantee.
