# 01 — Two Logger sync scenarios fail

Status: needs-triage
Work status: open

Found during [verified documentation](../../documentation/spec.md). Documentation work did not change runtime or test code.

## Current evidence

On Linux x86-64, `pnpm --filter @ofsdk/logger test:sync` fails these scenarios in `apps/logger/tests/sync.spec.ts`. CI does not run this suite.

- "restores and verifies many small files after a disconnect": restore made 68 and 67 token requests; the test expects 66 and 66.
- "selects incremental revisions and recovers interrupted work": the first round reported 63 files where the test expects 64.

## Acceptance checks

- [ ] Both scenarios pass, and CI runs the Logger sync suite.

## Comments
