# Release recovery guide (macOS DMG)

How to recover when a release workflow fails partway, or a macOS build is skipped
or leaves no DMG behind. Written after v0.0.13 lost its DMG to a cancelled
follow-up run and a broken filename-normalization loop (issue #87).

## The failure modes this covers

| Symptom | Cause | Fix |
|---|---|---|
| Release has Linux assets but no `.dmg` | follow-up run after `Build macOS release bundle` was cancelled, or the DMG-normalization step renamed nothing so upload failed silently | re-run the workflow from the failed job, or re-trigger with `gh workflow run` |
| `Upload macOS release assets` uploads a file that doesn't exist / wrong name | spaces or tabs in the DMG name broke argument parsing | fixed as of this guide: normalization uses `tr ' \t' '..'` and fails loudly when no DMG exists |
| Checksums don't match the uploaded file | checksum computed before renaming, or upload used a stale path | checksums are now recomputed against final on-disk names right before signing; verification step re-reads each asset after upload |
| Re-running the job duplicates assets | `gh release create/edit` is idempotent, but uploads previously were not guarded | both steps are idempotent: `delete-asset` first (best-effort) + `--clobber` on upload |

## Recovery procedure

1. **Identify the failed run:**
   ```sh
   gh run list -R mwbreur/apsis --workflow "Release" --limit 5
   gh run view <run-id> --log-failed   # or: gh run view <id> --json jobs
   ```

2. **Re-run from the failed job** (preferred — reuses compiled artifacts):
   ```sh
   gh run rerun <run-id> --failed
   ```
   If the failure was a cancelled follow-up job, trigger a fresh workflow run:
   ```sh
   gh workflow run "Release" --repo mwbreur/apsis   # adjust tag/branch as needed
   ```

3. **Verify assets after the run** — every release must carry all five drafts:
   ```sh
   gh release view <tag> -R mwbreur/apsis --json name,assets
   ```
   Expected asset names (note the dots — spaces/tabs are stripped from DMG
   filenames by the workflow): `Apsis.Console.dmg`,
   `Apsis.Console.mjs`, `SHA256SUMS.txt`-style checksums per platform.

4. **If the DMG is genuinely missing** (build job failed, was skipped, or the
   artifact expired): re-run the whole workflow from scratch:
   ```sh
   gh workflow run "Release" --repo mwbreur/apsis -f tag=<tag>   # or push a new tag
   ```
   The `Build macOS release bundle` job contains `if: ${{ !cancelled() }}`, so it
   runs even when dependent jobs fail.

5. **Never hand-edit assets of an in-flight release.** Wait for the run to
   finish, then use `gh release edit` / `gh attachment upload` for corrections.

## Why normalizing matters (and what changed)

`gh release upload` and `gh script exec` parse CLI arguments by whitespace —
a DMG named `Apsis Console.dmg` split into two tokens and the asset upload
dropped it. The old normalization loop used a `case` glob that mis-handled
every filename (it matched non-spaced names too, so the intended renames were
skipped or errored on clean names). The current loop:

- uses `nullglob` + an explicit `tr ' \t' '..'` transform;
- exits with a clear error if no `.dmg` exists post-build (fail loudly, not silently);
- recomputes SHA256SUMS against final names and verifies checksum content;
- re-reads each asset after upload to confirm it exists.

Keep all five properties when editing the workflow: `if: ${{ !cancelled() }}`,
the normalization loop, fail-loud on missing DMG, post-rename checksum + content
verification, and idempotent delete-then-upload (`--clobber`).
