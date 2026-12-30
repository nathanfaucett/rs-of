# 05 — Prevent drift and verify the full reader journey

Status: ready-for-agent
Work status: open

**Blocked by** 01, 02, 03, 04

**What to build** — Contributors get actionable CI failures when documentation becomes incomplete or unusable.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

The initial review did not execute all examples or check all API claims. Counts alone cannot establish correctness. Recheck against the implementation checkout.

## Acceptance checks

- [ ] Integrate README coverage, local link and heading checks, command validation and executable examples into existing CI. Reuse existing runners and document how to run checks locally.
- [ ] Prove failures with a missing README, broken anchor, invalid command and stale code example. Report the document and failing step. Verify a corrected checkout passes.
- [ ] Reconcile the final inventory with all ticket evidence. Independently repeat the root workflow on a clean checkout. Account for every example and API claim, including platform-specific manual checks. Keep gaps open until verified.
- [ ] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments
