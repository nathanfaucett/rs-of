# 01: Recover Attachment deletion

**Status:** ready-for-agent

**Blocked by:** None

Implement the Attachment deletion contract in the parent recovery specification for Entry deletion, Log deletion, and Entry edits. Include durable intent, safe retry across restart and independent synchronization, actionable cleanup errors, and accurate Log deletion confirmation. Verify failures before and after commit, late image delivery, concurrent changes, and unrelated Attachments through real owner and browser seams. Update current documentation and record persisted-data and protocol effects.

## Acceptance

- [ ] All Attachment deletion acceptance checks in the recovery specification pass.
- [ ] Logger history tickets 03 and 05 can be verified without suppressing cleanup errors.
- [ ] Focused tests and applicable browser and synchronization tests pass.

## Comments

Work in progress: SQL deletion intents and File System path retirement exist in the working tree, but automatic cleanup is deliberately blocked. Entry values are stored as one JSON value, so a concurrent image removal and unrelated field edit cannot yet merge safely. A per-field representation and real two-profile SQL and File System synchronization tests are needed before enabling retirement. The File System protocol change also requires a compatibility decision and full validation.
