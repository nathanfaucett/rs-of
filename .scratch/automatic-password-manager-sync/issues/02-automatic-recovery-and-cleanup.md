# 02: Automatic recovery and cleanup

**What to build:** A User can reload, background, reconnect, or renew a session and have synchronization resume automatically. Interrupted uploads and merges recover through their exact retained operations without repair controls. Signing out stops transport. Wrong-account and invalid-binding cases preserve local data and fail closed. The finished application has one automatic synchronization contract, with obsolete workflow code, tests, and guidance removed.

**Blocked by:** 01: Automatic background synchronization.

Status: ready-for-agent

Work status: resolved

## Acceptance checks

- [ ] Reload, page resume, focus, browser reconnect, and token renewal automatically restore established exchange without manual attachment or sync commands.
- [ ] Lifecycle triggers share one in-flight operation and never start competing upload, restore, merge, or attachment sessions.
- [ ] Empty local state remains idle until vault creation or backup restoration, which then triggers automatic synchronization.
- [ ] Pending first-upload publication and local-binding saves recover automatically using only the exact verified receipt and session.
- [ ] Pending merges automatically resume or resolve using only the exact retained operation, revisions, candidate, and verified session.
- [ ] Recovery cannot overwrite a competing binding, changed local history, changed remote history, or another account's data.
- [ ] Signing out and session replacement cancel active transport before credentials change; page teardown closes transport and page resume starts it again.
- [ ] A different account or Installation leaves the existing binding and local vaults untouched and reports a concise error.
- [ ] Errors explain retained local-data safety without instructions to configure Selection, Resource IDs, Management roles, or Device permissions.
- [ ] Obsolete manual workflow implementation, compatibility readers, tests, and documentation are deleted rather than retained as legacy paths.
- [ ] No backward-compatibility branch, metadata version, migration, or parallel synchronization contract is introduced.
- [ ] Focused application and Storage checks pass, followed by the complete affected real-backend Chromium scenario.
- [ ] Final evidence demonstrates recovery and later remote updates, not only successful attach or local assertions.

## Scope and non-goals

Complete recovery and cleanup for the automatic workflow delivered by ticket 01. Preserve native Device replication authorization and explicit identity or encrypted-file actions. Do not add durable replay, continuous delivery, multihop synchronization, new vault features, or support claims beyond the tested platform.

## Dependencies

Ticket 01 supplies the automatic orchestration, User/Application browser authorization, navigation status, and primary real-browser exchange coverage. Existing SDK publication receipts and pending-operation records provide the exact recovery boundaries.

## Current evidence and qualification limits

Current behavior requires explicit reattachment, retry, resolution, and cancellation actions. Unit tests cannot qualify browser lifecycle recovery. Completion requires reload and reconnect scenarios against the real backend with remote and local result checks.

## Comments

- Approved as the second and final tracer-bullet ticket.
