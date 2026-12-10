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

- [ ] Local startup and CRUD still work without Node discovery, OIDC, Storage, or a network.
- [ ] Local unified setup permits Logger's exact origin using generic application-origin configuration, and existing application origin behavior remains qualified.
- [ ] After sign-in and consent, Logger attaches the exact `logger` SQL Database and `logger-attachments` File System in the verified User/Application namespace without accepting duplicate Resource names.
- [ ] The UI displays useful synchronization status and failures for both Resources without claiming that attachment alone proves synchronization.
- [ ] Real-backend public-UI acceptance covers first upload, changed content after edits, clean-profile restore of records and images, independent offline edits, and merge.
- [ ] Signing out detaches synchronization without deleting local Logs, Entries, Attachment metadata, or File System content.
- [ ] Identity replacement and obsolete completions cannot publish data into a replacement session or namespace.
- [ ] Storage contains plaintext Logger application data; no vault password, key wrapping, or encryption workflow is introduced.
- [ ] Affected Logger, SDK/Storage adapter, unified composition, check, lint, and real-backend browser tests pass.

## Evidence and qualification limits

Password Manager provides prior art for named SQL attachment and real-backend Chromium acceptance. Ticket 02 provides the File System synchronization seam. This ticket qualifies only the exercised Logger workflows and browser, not every browser, native two-Device convergence, or continuous remote delivery.

## Comments
