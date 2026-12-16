# 01: Distinct icons per sync channel

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

The sync status shows one icon per channel: a p2p icon for direct device sync and a cloud icon for Cloud backup. The File sync channel is removed. File content rides the same direct exchange as records, so it has no separate state.

## Acceptance

- [x] Direct sync and Cloud backup each keep their own idle icon; transient states share one spinner.
- [x] No File sync channel, `files` prop, or file status state remains.

## Comments

Resolved. `packages/ui/src/lib/SyncStatus.svelte` renders two channels with `ArrowLeftRight` and `Cloud` idle icons. The `files` prop is gone. The Logger `application.svelte.ts` no longer keeps image sync status state; an image sync failure logs a console warning, because the record channel already reports the exchange.

Verified by the Logger unit tests (85) and the Logger devices suite (12 tests).
