# 04: Synchronize Logger through the existing Application SDK

**What to build:** A user can optionally sign in to Logger, automatically synchronize both local Resources, see meaningful status, restore into a clean browser profile, merge offline work, and sign out without deleting local data.

**Blocked by:** 03 — Record Meals and Bowel Movements with offline-first images

**Status:** ready-for-agent

## Scope and non-goals

- Register Logger's exact browser origin through generic local application-origin configuration rather than another application-specific option.
- Attach the existing open SQL Database and File System handles through the public SDK/Storage adapter seams.
- Reuse existing identity, authorization, status, detach, guarded restore, merge, and recovery behavior.
- Keep Logger data plaintext in local persistence and synchronized Storage; do not add encryption or key recovery.
- Do not add Device Selection, Management policy, a second identity model, or application-specific transport.

## Acceptance checks

- [x] Local startup and CRUD still work without Node discovery, OIDC, Storage, or a network.
- [ ] Local unified setup permits Logger's exact origin using generic application-origin configuration, and existing application origin behavior remains qualified.
- [x] After sign-in and consent, Logger attaches the exact `logger` SQL Database and `logger-attachments` File System in the verified User/Application namespace without accepting duplicate Resource names.
- [x] The UI displays useful synchronization status and failures for both Resources without claiming that attachment alone proves synchronization.
- [x] Real-backend public-UI acceptance covers first upload, changed content after edits, clean-profile restore of records and images, independent offline edits, and merge.
- [x] Signing out detaches synchronization without deleting local Logs, Entries, Attachment metadata, or File System content.
- [x] Identity replacement and obsolete completions cannot publish data into a replacement session or namespace.
- [x] Storage contains plaintext Logger application data; no vault password, key wrapping, or encryption workflow is introduced.
- [ ] Affected Logger, SDK/Storage adapter, unified composition, check, lint, and real-backend browser tests pass.

## Evidence and qualification limits

Password Manager provides prior art for named SQL attachment and real-backend Chromium acceptance. Ticket 02 provides the File System synchronization seam. This ticket qualifies only the exercised Logger workflows and browser, not every browser, native two-Device convergence, or continuous remote delivery.

## Comments

- Work status: in progress. SQL side resolved and validated: `sdk.attachSqlDatabase` attaches the `logger` Database through the Storage WS; real-backend `tests/sync.spec.ts` passes 1/1 against a real unified-server (first upload, online edit sync, sign-out keeps local data, signed-out edit does not sync, re-sign-in sync, two-profile offline merge, clean-profile restore). Unified-server gained generic `--app-origin` for Logger's origin.
- Remaining: attach the `logger-attachments` FileSystem through the SDK FS seam from ticket 02 (register the named FS resource in the User/Application namespace once, sync content over the approved-peer transport), show status for both Resources in the UI, and detach both on sign-out without deleting local data.

- Current work status: in progress.
- Logger attaches the open SQL Database and File System through the existing SDK. Real-Node Chromium covers SQL edits and merge, exact image restore after the source closes, pending-image recovery, distinct offline photo additions, and local retention after sign-out. The IdP serializes refresh-token writes so simultaneous Resource token requests do not conflict. The Password Manager dependent check reached a synchronized vault but stopped at a stale vault-button selector. Focused IdP tests and Clippy passed; the feature-powerset run stopped in existing no-default-feature JWT test compilation. Keep the dependent acceptance check open.
