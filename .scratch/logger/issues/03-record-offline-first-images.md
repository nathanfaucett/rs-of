# 03: Record Meals and Bowel Movements with offline-first images

**What to build:** A user can create Meals and Bowel Movements Logs, attach and caption images, edit or remove them, and reopen or synchronize the resulting Entries without losing content. SQL owns Logger records and Attachment references; the offline-first File System owns image bytes.

**Blocked by:** 01 — Create and reopen a local Diary Log; 02 — Expose public offline-first File System synchronization

**Status:** ready-for-agent

## Scope and non-goals

- Add required and optional image fields, multiple Attachments where configured, captions, image previews, bounded web-friendly import, and the Meals and Bowel Movements Templates.
- Add optional image support to Diary Entries.
- Use the stable `logger-attachments` File System for immutable image content and SQL for Attachment metadata and Entry references. Do not store image blobs in SQL.
- Coordinate the two public store interfaces behind the Logger store. Do not invent cross-Resource transactions or Logger-specific reconciliation.
- Do not add the general Log field editor, Walks, Kid Counts, summaries, or reminders.

## Acceptance checks

- [x] Meals requires an image and supports optional text; Bowel Movements requires an image and supports an optional description; Diary supports optional images.
- [x] Image fields enforce required state and configured attachment counts, and the UI explains application-wide image count and byte limits.
- [x] Import produces bounded image content, media type, encoded size, dimensions, stable identity, and optional caption.
- [x] Image bytes are written immutably to the File System before SQL publishes an Entry reference; failed imports or failed SQL publication leave no partial visible Attachment.
- [x] Editing an image creates a new Attachment identity and content path rather than mutating bytes in place.
- [x] Entry deletion removes SQL references before File System content, and failed content removal does not corrupt the visible Entry history.
- [x] A converging Entry whose SQL metadata arrives before File System content shows a bounded pending/unavailable state and recovers when content arrives.
- [x] No automatic garbage collection removes File System content based only on one browser's SQL snapshot.
- [x] Offline browser acceptance covers image create, preview, caption, edit, remove, reload, and continued use with real SQL, OPFS, and IndexedDB.
- [x] The synchronization gate uses at least 100 MiB of compressed File System image content and passes initial upload, clean-profile restore, incremental addition, offline edit merge, and reopen.
- [x] Focused tests, real composition tests, check, lint, and production build pass.

## Evidence and qualification limits

This ticket is not complete if the 100 MiB gate fails or if images are moved into SQL to avoid that failure. Real-backend acceptance is limited to the exercised composition and browser. Ticket 04 exposes the complete signed-in workflow through Logger UI.

## Comments

- Work status: in progress. Image fields, Meals/Bowel Movements required-image templates, captions, previews, and immutable write-before-SQL attachments are implemented (`apps/logger/src/lib/store/attachments.ts`, `ui/ImageInput.svelte`, `ui/AttachmentImage.svelte`); image bytes live in the `logger-attachments` FileSystem, never in SQL.
- Remaining: offline browser acceptance for image create/preview/caption/edit/remove/reload, and the >=100 MiB synchronization gate (initial upload, clean-profile restore, incremental add, offline merge, OPFS reopen, metadata-before-content pending state) over the public FS/SDK seam from ticket 02.

- Current work status: resolved on `logger` for Chromium and the local unified Node.
- The `offs` range-read fix removed the read amplification that stalled the direct-peer gate. The direct-peer gate now passes repeatedly. The signed-in Storage gate passed with more than 100 MiB of encoded JPEGs, matching SHA-256, incremental addition, offline merge, and reopen. Real-Node Chromium also delays the file stream so Logger shows a pending image, then recovers without a reload.
