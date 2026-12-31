# 01 — Two Logger sync scenarios fail

Status: needs-triage
Work status: resolved

Found during [verified documentation](../../documentation/spec.md). Documentation work did not change runtime or test code.

## Current evidence

On Linux x86-64, `pnpm --filter @ofsdk/logger test:sync` fails these scenarios in `apps/logger/tests/sync.spec.ts`. CI does not run this suite.

- "restores and verifies many small files after a disconnect": restore made 68 and 67 token requests; the test expects 66 and 66.
- "selects incremental revisions and recovers interrupted work": the first round reported 63 files where the test expects 64.

## Acceptance checks

- [x] Both scenarios pass, and CI runs the Logger sync suite.

## Comments

- The product was correct. Commit `565eacb0` pages selection at 64 paths, so restore needs one more token request for each extra page and a round reports two pages. The tests now expect this.
- The suite also failed in a clone not named `of`, because the test copied the Portless host naming rule. It now asks `portless get`.
- All ten scenarios passed on Linux x86-64. Eight ran in one pass that a local time limit then stopped; the last two passed in a second run.
- CI has a new `logger-sync` job. It has not run in CI yet.
