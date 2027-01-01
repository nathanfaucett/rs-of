# 12: Show import progress

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User who imports a large Bitwarden file sees progress, and the page stays responsive.

## Acceptance checks

- [ ] Find and record where the time goes before a change.
- [ ] Import shows the current step, with a count where the app can measure it, and announces it at a reasonable rate.
- [ ] The page responds during import, and leaving it asks for confirmation.
- [ ] Import stays one local batch: a failure adds nothing.
- [ ] Record the time for 1,000 items before and after.

## Scope and evidence

Import of 1,000 items took 26 seconds with no progress. The cause is not known.

## Comments
