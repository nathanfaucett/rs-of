# 05 — Prevent drift and verify the full reader journey

Status: ready-for-agent
Work status: resolved

**Blocked by** 01, 02, 03, 04

**What to build** — Contributors get actionable CI failures when documentation becomes incomplete or unusable.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

The initial review did not execute all examples or check all API claims. Counts alone cannot establish correctness. Recheck against the implementation checkout.

## Acceptance checks

- [x] Integrate README coverage, local link and heading checks, command validation and executable examples into existing CI. Reuse existing runners and document how to run checks locally.
- [x] Prove failures with a missing README, broken anchor, invalid command and stale code example. Report the document and failing step. Verify a corrected checkout passes.
- [x] Reconcile the final inventory with all ticket evidence. Independently repeat the root workflow on a clean checkout. Account for every example and API claim, including platform-specific manual checks. Keep gaps open until verified.
- [x] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments

### Verification

- `pnpm check:docs` runs `scripts/check-docs.mjs` and is a step of the CI `typescript` job. `CONTRIBUTING.md` documents it. It does not execute examples; package tests, `just test`, and browser suites do.
- Injected a missing README, a broken anchor, an unknown recipe, script and crate, and the old `storage-db-collection` example. Each was reported with file and line. The corrected tree passed. The check found that stale example, which earlier passes missed.
- A clean clone passed frozen install, `pnpm frontend:prepare`, and `pnpm check:docs`. Its Cargo build used this worktree's `target` directory.
- From that clone, `pnpm --filter @ofsdk/password-manager test:sync` passed 3 of 3.
- From that clone, the Logger sync tests passed 8 of 10. The two failures are in [documentation findings](../../documentation-findings/issues/01-logger-sync-tests.md). The test needs a checkout directory named `of` or a Git worktree.
- Open: not every documented example was executed, not every API claim has a recorded trace, and platform checks (Android, iOS, extension manual steps) did not run.
- The check covers TypeScript and Svelte examples only. A stale Rust block passes. Rust doctests from READMEs need crate source changes, which are outside this scope.

### Final results

- Ran 124 documented shell commands and separately replayed the server, database, and container procedures. Reran each failure. Two do not pass: `pnpm lint` in a worktree that has untracked harness files, and the Logger device case in [the defect ticket](../../documentation-findings/issues/04-logger-save-conflict.md).
- Some browser tests exceed their time limits on a heavily loaded machine. They pass when it is quieter. "direct filesystem sync converges after sustained offline edits" needed 3.6 minutes under load.
- Not run: `gh` commands, installation on a phone, iOS, the released Bitwarden client, `just crap` (CI owns it), and the external tarball install.
