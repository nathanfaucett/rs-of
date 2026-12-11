# 01: Create and reopen a local Diary Log

**What to build:** A user can create a Diary Log, record and manage timestamped multiline-text Entries, see them in chronological history, and reopen everything after an offline reload. This establishes the Logger application, domain module, SQL store, and first end-to-end browser workflow.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

## Scope and non-goals

- Build the local-first application shell, production offline delivery, explicit SQL initialization, and public Logger store interface.
- Include the Diary Template's multiline-text workflow and Entry create, edit, confirmed delete, and ungrouped history behavior.
- Do not add image fields, sign-in, synchronization, a general field editor, grouping, summaries, or reminders in this ticket.
- Do not copy Password Manager's vault or encryption domain.

## Acceptance checks

- [x] A signed-out user with no services running can create a Diary Log and multiline-text Entries.
- [x] An Entry has an editable occurrence timestamp, and history uses occurrence time rather than creation time.
- [x] The user can edit and confirm deletion of an Entry and see the history update correctly.
- [x] Entry field values reference stable field identities rather than labels.
- [x] Local records use the persistent `logger` SQL Database through the public offline-first SQL facade; UI code does not issue SQL.
- [x] A production-build browser test creates data, reloads offline, and continues local Entry CRUD with the real SQL WASM and IndexedDB.
- [x] Logger's focused tests, check, lint, and production build pass.
- [x] The Logger store interface hides SQL schema, migrations, transactions, and commit subscriptions from views.

## Evidence and qualification limits

Logger does not exist yet. This ticket qualifies only local Diary text behavior in the exercised browser. It does not qualify synchronization, image persistence, other Templates, or other browser engines.

## Comments

- Work status: resolved on integration branch `logger` (rebased onto origin/main).
- Evidence: domain vitest 52/52 (`pnpm --filter @ofsdk/logger test`); offline Playwright suite 3/3 (`playwright.offline.config.ts`): signed-out startup, offline Log+Entry CRUD with service-worker reload, blank Log edit/delete offline. No identity, Node, or network required.

- Current work status: resolved.
- The offline and mixed-template Chromium suites verify signed-out Diary creation, occurrence-time history, offline reopen, and local Entry edits and deletion. Stable field IDs and SQL access remain behind the Logger store.
