# 08: Sync-chain restart uses the shared confirmation

**What to build:** the last inline destructive confirmation in the app moves to the shared dialog idiom, so no destructive action in Logger asks for a two-step inline confirm. Starting a new sync chain, which leaves the current Room and its approved devices, confirms in the shared confirmation dialog.

**Blocked by:** 03 (Entry edit and delete with the shared confirmation dialog)

**Status:** ready-for-agent
**Work status:** resolved

- [x] Starting a new sync chain asks for confirmation in the shared confirmation dialog, naming what the action leaves behind.
- [x] Declining the confirmation closes the dialog and changes nothing about the bound Room or its approvals.
- [x] The inline two-step "Start a new sync chain" confirm/cancel pair no longer renders.
- [x] A failed restart shows a recoverable error and leaves the Room bound.
- [x] The disabled device-setup actions keep their explanation of what must happen first.


## Comments

One durable atomic commit point for the Room transition, reload reconciliation, and concurrent-tab coordination are the tracked follow-up work in `.scratch/logger-recovery` (issue 02).
Resolved on the `logger-history-interactions` integration branch. Verified on desktop and on a 390x844 mobile viewport.