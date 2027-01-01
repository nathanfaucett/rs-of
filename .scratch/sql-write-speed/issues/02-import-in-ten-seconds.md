# 02: Import 1,000 items in less than 10 seconds

Status: ready-for-agent

Work status: open

Blocked by: 01

Spec: [Write many SQL rows fast in the browser](../spec.md)

## What to build

A User imports 1,000 items into Password Manager in less than 10 seconds on the measured machine.

## Acceptance checks

- [ ] Profile the import after ticket 01, and record where the remaining time goes before a change.
- [ ] Import of 1,000 logins into an empty vault takes less than 10 seconds. Record the machine, its load, and at least 3 runs.
- [ ] If the target is not possible without a larger change, record the cause and the options, and set `Status: needs-info`.
- [ ] Import stays one local batch: a failure, a lock, or a closed page adds nothing.
- [ ] Progress still updates, and the page responds during import.
- [ ] The Password Manager offline, extension, and sync suites pass.

## Scope and evidence

10 seconds is a proposed target, not a measured result. If ticket 01 already meets it, record the measurements and close this ticket. Fix the cause in the context that owns it. Do not add a second import path.

## Comments
