# 02: Import 1,000 items in less than 10 seconds

Status: ready-for-agent

Work status: resolved

Blocked by: 01

Spec: [Write many SQL rows fast in the browser](../spec.md)

## What to build

A User imports 1,000 items into Password Manager in less than 10 seconds on the measured machine.

## Acceptance checks

- [x] Profile the import after ticket 01, and record where the remaining time goes before a change.
- [x] Import of 1,000 logins into an empty vault takes less than 10 seconds. Record the machine, its load, and at least 3 runs.
- Not applicable. The measured imports met the target without a larger change.
- [x] Import stays one local batch: a failure, a lock, or a closed page adds nothing.
- [x] Progress still updates, and the page responds during import.
- [x] The Password Manager offline, extension, and sync suites pass.

## Scope and evidence

10 seconds is a proposed target, not a measured result. If ticket 01 already meets it, record the measurements and close this ticket. Fix the cause in the context that owns it. Do not add a second import path.

## Comments

2027-01-01. After ticket 01, 6,004 record reads took 22.75, 21.30 and 14.43 s across the three runs. Each row required a conflict lookup, a tombstone check, an existence check, a mutation load and two unique index scans. Insert now checks the ID and tombstone during the mutation load. One prefix scan checks both live and deleted index claims. Custom row codecs that override mutation must handle the new insert mode. No app, wire or stored data change is required.

AMD Ryzen 7 5800H, 16 logical CPUs, 30 GiB RAM, Linux, headless Chromium 156.0.8078.4, production build. Each run used a fresh empty vault and 1,000 synthetic Bitwarden logins from the offline test fixture. Timed from click to completion message. One-minute load 3.41 to 3.81, CPU 74–86% idle just before the runs. Times were 3.573, 3.039 and 5.684 s. Each run opened 3,004 record reads, two metadata reads and one write transaction. Under heavy load before the transaction allocation change the implementation took 14.72, 21.76 and 7.00 s.

Offline passed 38 tests including lock, progress and interaction. Separate browser checks closed the page or aborted the IndexedDB write during 500-item imports. Neither left items after reopening and unlocking. Sync passed all three tests. The extension redirect test timed out under load, then passed alone and in a full rerun (30 passed, one native shortcut skipped because xdotool was unavailable).

After compilation stopped, a back-to-back check served both production builds with the same static server. Baseline took 52.558 s at one-minute load 7.95 to 4.41. Final runs took 3.007, 3.019 and 3.011 s at load 4.41 to 4.34. The transaction counts stayed at 52,003 and 3,007 respectively.
