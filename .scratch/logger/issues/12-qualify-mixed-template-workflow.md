# 12: Qualify the complete mixed-template workflow

**What to build:** A user can use every built-in Template, every supported field type, offline-first image persistence, timestamp grouping, Summaries, synchronization, and running-app reminders as one complete Logger workflow, with the final product documentation and qualification limits accurate.

**Blocked by:** 04 — Synchronize Logger through the existing Application SDK; 07 — Add choice fields and safe Log schema changes; 09 — Add timestamped Summaries; 11 — Deliver running-app browser notifications

**Status:** ready-for-agent

## Scope and non-goals

- Run the complete acceptance workflow across Diary, Meals, Walks, Kid Counts, and Bowel Movements.
- Fix only integration defects exposed by the complete workflow; do not add features that are outside the Logger specification.
- Update current Logger documentation, support status, and browser qualification limits.
- Do not add closed-browser notifications, encryption, automatic unit conversion, field quotas, analytics, native packaging, or Logger-specific synchronization protocols.

## Acceptance checks

- [x] Every Template creates an independent Log with the specified fields, units, image requirements, grouping, and disabled default reminders.
- [x] Diary, Meals, Walks, Kid Counts, and Bowel Movements each pass public-UI create, edit, Entry CRUD, image handling, and history workflows.
- [x] All field types, number units, choice options, archiving, and replacement behavior preserve historical values.
- [x] Unscheduled and repeated Entries are accepted; reminder configuration never restricts Entry creation.
- [x] Day, week, month, and ungrouped views derive from occurrence timestamps, and Summaries remain correct across those views.
- [x] SQL records and Attachment metadata remain in SQL, while image bytes remain in the offline-first File System; no image blobs are stored in SQL.
- [x] The 100 MiB photo corpus still passes first upload, clean-profile restore, incremental addition, offline edit merge, and reopen.
- [x] Offline restart works without identity or services; real-backend first upload, changed content, clean restore, merge, sync status, and sign-out pass through the public UI.
- [x] Sign-out does not delete local Logger data, and plaintext behavior is documented without claiming OIDC encryption.
- [x] Running-app notifications pass controlled-clock permission and duplicate tests; closed-browser reminders are explicitly documented as unsupported.
- [x] Focused tests, browser tests, real composition tests, affected dependent checks, check, lint, and production build pass.

## Evidence and qualification limits

This final ticket turns individual slices into qualified end-to-end behavior. Any failed acceptance item blocks completion. Qualification remains limited to the exercised browser, composition, workflows, and recorded limits; it does not imply all browsers, native two-Device convergence, closed-browser notifications, or production health-data handling.

## Comments

- Work status: open, blocked on 02/03/04/11 completion. Remaining: end-to-end mixed-template public-UI workflow across Diary, Meals, Walks, Kid Counts, and Bowel Movements; the >=100 MiB attachment gate run; `apps/logger/README.md` plus root README repository-map/status entries; final qualification limits (exercised browser/composition only, no closed-browser notifications, plaintext local+synced data, no OIDC encryption claim).

- Current work status: resolved on `logger`.
- Final mixed-template public-UI qualification passed in Chromium. Logger runs 54 domain tests, 27 offline/history/reminder/field tests, 4 real-backend tests, and the >100 MiB photo corpus. Rust workspace tests, curated feature sets, IdP feature-powerset, Clippy, TypeScript check, lint, and Logger production build pass. Full recursive `pnpm test` was not asserted; affected package tests and real suites are the recorded qualification.
