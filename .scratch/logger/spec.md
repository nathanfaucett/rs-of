# Logger application

Status: ready-for-agent

Product milestone: M4, additional application client support. This application does not block M2 or M3.

## Problem Statement

Users need one personal logging application for different kinds of records. A meal, diary entry, walk, child count, and bowel movement do not have the same fields or presentation. Existing note and tracker applications often force users into a fixed record format or fixed logging cadence.

The user needs to configure each Log, attach images, record Entries at any time, group history by time, add summary text, and receive optional reminders. Data must work offline and synchronize through infrastructure the user controls.

## Solution

Build Logger as a local-first browser application. A user can create a blank Log or copy a built-in Template, configure its fields and display behavior, and record any number of timestamped Entries. Image fields support photographs and captions. History can be ungrouped or grouped by day, week, or month without changing the underlying records.

A Log can have one optional Reminder Schedule. The schedule only controls reminders; it never restricts Entry creation. A Meals Log can remind the user about breakfast, lunch, and dinner while still allowing snack Entries at any other time.

Local use requires neither an account nor a network. Logger uses the offline-first `@ofsdk/sql` package for records and the offline-first `@ofsdk/file-system` package for image content. Optional sign-in synchronizes both through the existing Application SDK. Browser notifications are supported only while Logger is running.

## User Stories

1. As a user, I want to create a blank Log, so that I can define a record format that fits my needs.
2. As a user, I want to create a Log from a built-in Template, so that I can start with a useful configuration.
3. As a user, I want a Template-created Log to be independent of its Template, so that my changes do not alter the Template or other Logs.
4. As a user, I want a Diary Template with multiline text and optional images, so that I can keep daily diary entries.
5. As a user, I want a Meals Template with an image and text, so that I can record what I eat.
6. As a user, I want a Walks Template with distance, duration, text, and images, so that I can record my walks.
7. As a user, I want a Kid Counts Template with an integer count and optional text, so that I can record counts without building the Log myself.
8. As a user, I want a Bowel Movements Template with an image and description, so that I can keep a visual history.
9. As a user, I want to edit a Log's name and configuration, so that the Log remains useful as my needs change.
10. As a user, I want short-text, multiline-text, number, boolean, single-select, multi-select, date, time, date-time, and image fields, so that one application can support different logging styles.
11. As a user, I want to configure field labels, help text, required state, defaults, and order, so that the Entry form is clear.
12. As a user, I want number fields with integer or decimal validation, minimums, maximums, and steps, so that numeric Entries are consistent.
13. As a user, I want a number field with a fixed unit such as kids, so that the meaning of a value is visible.
14. As a user, I want a number field with selectable units such as kilometers or miles, so that I can record values in the unit I used.
15. As a user, I want duration values recorded in minutes or hours, so that Walk Entries fit different durations.
16. As a user, I want the entered amount and selected unit preserved without automatic conversion, so that Logger does not silently change my records.
17. As a user, I want to archive a field without losing its historical values, so that old Entries remain readable after configuration changes.
18. As a user, I want to replace a field when its type must change, so that existing values are not reinterpreted as an incompatible type.
19. As a user, I want adding a required field to leave historical Entries readable, so that a configuration change does not invalidate my history.
20. As a user, I want each Entry to have an editable occurrence timestamp, so that I can record events when they happened rather than when I opened Logger.
21. As a user, I want to add an Entry outside the Reminder Schedule, so that I can record snacks and other unscheduled events.
22. As a user, I want to add multiple Entries during one scheduled period or at the same time, so that Logger does not impose a hidden quota.
23. As a user, I want required and optional image fields, so that different Logs can enforce different photographic needs.
24. As a user, I want to attach multiple images when a field permits them, so that one Entry can contain more than one view.
25. As a user, I want image captions, so that I can describe what each image shows.
26. As a user, I want to edit an Entry, so that I can correct its timestamp, values, images, or captions.
27. As a user, I want to delete an Entry after confirmation, so that I can remove a record I no longer want.
28. As a user, I want an ungrouped chronological history, so that I can view Entries as a simple log.
29. As a user, I want day, week, and month history grouping, so that I can inspect related Entries together.
30. As a user, I want to configure the first weekday, so that weekly history matches my convention.
31. As a user, I want grouping changes to affect only presentation, so that no Entry is rewritten when I change the view.
32. As a user, I want to add summary text at a timestamp, so that I can summarize a day of meals or another period.
33. As a user, I want a summary to remain visible when I change history grouping, so that changing the view does not hide or orphan it.
34. As a user, I want to edit and delete summaries, so that I can maintain the text associated with my history.
35. As a user, I want local Log, Entry, summary, and image operations to work without sign-in, so that identity is not a prerequisite for logging.
36. As a user, I want Logger to reopen my local data after an offline reload, so that I can continue using it without a network.
37. As a user, I want optional OIDC sign-in, so that I can synchronize through my own Installation.
38. As a user, I want automatic SQL and File System synchronization after sign-in, so that I do not need to manage a second synchronization workflow.
39. As a user, I want a clean browser profile to restore my synchronized Logs and images, so that a new browser can recover my data.
40. As a user, I want independent offline edits to merge after reconnection, so that work on different browsers is retained.
41. As a user, I want visible synchronization status, so that I can tell whether local data has synchronized.
42. As a data owner, I want plaintext application data without a separate encryption password, so that recovery does not require a second key-management workflow.
43. As a user, I want a Log without a Reminder Schedule, so that reminders remain optional.
44. As a user, I want multiple daily reminder times, so that Meals can remind me about breakfast, lunch, and dinner.
45. As a user, I want weekly, monthly, and custom recurrence, so that reminders fit different routines.
46. As a user, I want reminder times interpreted in a named local time zone, so that wall-clock reminders remain meaningful across calendar changes.
47. As a user, I want reminders to remain independent of Entry creation, so that recording a snack does not change a meal reminder.
48. As a user, I want browser notifications while Logger is running, so that I can be reminded without a server-side scheduler.
49. As a user, I want denied notification permission to leave logging and in-app reminder information available, so that notification permission is not a requirement.
50. As a user, I want notification permission and enablement to be specific to each browser, so that synchronizing a Log does not unexpectedly enable notifications elsewhere.
51. As a user, I want Logger to state that closed-browser reminders are not provided, so that I do not rely on unsupported notification behavior.
52. As a user, I want realistic photo histories to upload and restore successfully, so that image synchronization does not fail as my history grows.

## Implementation Decisions

### Application composition

- Build a new Svelte 5 and SvelteKit application named Logger.
- Reuse the existing static browser, service-worker, SQL, SDK, UI, headless, forms, validation, and test patterns established by Password Manager. Do not copy Password Manager's vault or encryption domain.
- Local application startup and the SQL handle must not depend on Node discovery, OIDC, Storage availability, or a network.
- Register Logger's exact browser origin with local unified composition and test launchers. Prefer generic application-origin configuration over adding another application-specific origin option.
- One Application Resource namespace contains all Logger data for the signed-in User. It uses one SQL Resource for records and one File System Resource for image content. Do not create one Resource per Log.

### Domain model

- **Log** is the configured collection and owns its fields, time zone, history defaults, and optional Reminder Schedule. Do not add a separate Log Type entity.
- **Entry** is one recorded event with a stable identity, Log identity, occurrence instant, field values, creation metadata, and update metadata.
- **Field** has a stable identity. Entry values reference that identity rather than a label.
- **Attachment** is SQL metadata that references immutable image content stored in the offline-first File System. The File System owns bytes; SQL owns the reference, caption, dimensions, media type, and ownership relationship.
- **Template** is immutable built-in configuration data. Creating a Log copies the Template with new stable identities; there is no live link back to the Template.
- **Summary** has a stable identity, Log identity, occurrence instant, and text. It is not attached to a generated display group.
- **Reminder Schedule** is optional Log configuration. It has no ownership of Entries and no completion state.

### Built-in Templates

- Diary: required multiline text, optional images, day grouping, and a disabled daily evening reminder.
- Meals: required image, optional text, day grouping, summary support, and three disabled daily reminder times.
- Walks: optional distance, duration, multiline text, and images; day grouping and a disabled daily reminder.
- Kid Counts: required integer count with a fixed kids unit, optional text, day grouping, and a disabled custom daily reminder.
- Bowel Movements: required image, optional description, day grouping, and no default Reminder Schedule.
- Every Template reminder starts disabled. Template creation must not request notification permission.

### Fields and values

- Validate Log definitions and Entry values at the domain module interface before persistence.
- Support common field configuration for label, help text, required state, default value, and display order.
- Number fields support integer-only or decimal values, optional minimum, maximum, step, and default amount.
- A number field may have no unit, one fixed unit, or several selectable unit options. Unit options have stable identities, labels, and optional symbols.
- A number value stores both the entered amount and the selected unit identity when units are enabled.
- Units do not imply conversion. Changing units does not recalculate the amount, and numeric validation applies to the entered amount.
- Select options also have stable identities. Archive removed options when historical values reference them.
- Field type is immutable after Entries reference the field. The user creates a replacement field and archives the old field instead.
- Archiving a field hides it from new Entry forms while retaining its definition and historical values for display.
- Adding or changing required validation applies to new and edited Entries; it does not invalidate or block reads of historical Entries.
- Entry deletion is explicit, confirmed, and synchronized. The first version does not add a trash or retention workflow.

### Entries and images

- The occurrence timestamp defaults to the current time and remains editable.
- Permit any number of Entries at any instant, including Entries outside reminder times and Entries with identical timestamps.
- Image fields define required state and minimum/maximum attachment counts. Logger also applies conservative application-wide count and encoded-byte limits and explains them in the editor.
- Convert imported images to bounded web-friendly content before persistence. Retain the selected image content, media type, encoded size, dimensions, optional caption, and stable identity.
- Image import failures must not leave an Entry referencing missing or partial Attachment content.
- Use the existing file input and browser image-capture capabilities; do not require a native host.
- SQL is authoritative for Entry references to Attachments; the File System is authoritative for Attachment bytes. A Logger store operation coordinates both facades but cannot make a cross-Resource transaction atomic.
- Before an Entry publishes a reference, write immutable image bytes to the File System using a stable Attachment identity and derived path. Then publish Attachment metadata and the Entry reference through SQL.
- If the SQL publication fails after content exists, remove the unreferenced local File System write. Do not leave a user-visible partial Entry.
- Editing an image creates a new immutable Attachment identity and content path. Do not mutate image bytes in place.
- Entry deletion removes SQL references before removing File System content. A remote view may temporarily have an Entry whose image is absent while the two offline-first Resources converge; display it as content pending or unavailable, not as a corrupt Entry.
- Do not garbage-collect File System content based only on one browser's SQL snapshot. User-initiated deletion may remove content, but global unreferenced-content cleanup needs a coordinated contract and is not an automatic side effect of one local read.

### History and summaries

- History order and grouping use occurrence time, never creation time.
- Support no grouping, day, week, and month. Weekly grouping has a configurable first weekday.
- Each Log has an IANA time zone, defaulting to the creating browser's time zone. Use this zone consistently for Entry history buckets and reminder wall-clock times.
- Store occurrence instants unambiguously. Changing the Log time zone changes presentation and future reminder calculations without rewriting Entry or Summary instants.
- Grouping is derived in queries and presentation. Entries and Summaries never contain a generated group identity.
- A Log may temporarily override its default history grouping without editing the saved configuration.
- A Summary is displayed with the group containing its occurrence instant. In ungrouped history it appears chronologically with Entries.
- Multiple Summaries may occur in one display group. Changing grouping must not rewrite, move, hide, or delete Summary records.

### Reminder Schedules and notifications

- A Log has zero or one Reminder Schedule. Multiple local times are supported within that schedule.
- Support every N days, every N weeks with selected weekdays, and every N months with selected month days. This is the custom recurrence model; do not add cron or RRULE.
- Support an optional start date, end date, and reminder offset.
- Monthly occurrences on dates absent from a month are skipped. Do not implicitly move them to the last day.
- Calculate reminders from local wall-clock times in the Log time zone. For daylight-saving gaps, shift a nonexistent time forward by the gap. For repeated times, select the earlier instant.
- Do not calculate due, overdue, completed, missed, quota, or streak state. Do not create empty Entries or suppress future reminders because an Entry exists.
- Calculate the next future occurrence on application start, schedule or time-zone changes, focus, and visibility restoration. Closed periods do not produce a notification backlog.
- Notification permission and per-browser enablement are origin-local. Reminder Schedule configuration can synchronize, but permission and delivery state must not synchronize.
- Request permission only from an explicit user action. Denied or unsupported notifications leave in-app next-reminder information and all logging behavior intact.
- Deliver best-effort notifications only while Logger is running. Background browser throttling may delay delivery. Do not claim closed-browser, exact-alarm, push, or native notification support.
- Prevent duplicate delivery of the same occurrence in one browser, including after a late timer or application reload.

### Module interfaces

- The domain module exposes Log and Entry validation, Template instantiation, history grouping, Summary placement, and Reminder Schedule occurrence calculation. It has no SQL, Svelte, notification, or wall-clock dependencies; callers supply the current time.
- The Logger store module exposes Log, Entry, Summary, and Attachment operations and read models for application views. Its interface hides SQL statements, schema creation, migrations, transactions, File System paths, image encoding, Resource commit subscriptions, and cross-Resource recovery details.
- The synchronization module accepts the open SQL Database and File System handles and attaches both through ApplicationSdk or the equivalent public Storage adapter seams. It does not accept Resource names twice or implement transport, reconciliation, token acquisition, or publication recovery.
- The reminder module consumes calculated occurrences and exposes the next reminder and delivery actions. A browser adapter owns Notification permission and presentation. Origin-local delivery state is behind the same module interface.
- Svelte views call these public module interfaces. Domain rules, SQL, recurrence calculations, and notification permission handling must not be implemented inside Svelte components.

### Persistence, synchronization, and privacy

- Use one persistent SQL Database with the stable name and Storage creation key `logger` for Log definitions, Entries, Summaries, and Attachment metadata. Use one offline-first File System with the stable name `logger-attachments` for Attachment image bytes. Do not store image blobs in SQL.
- Store Log configuration and Entry field values as validated structured data keyed by stable field identity. Keep domain validation independent from SQL row decoding.
- Use explicit SQL migrations through the existing SQL facade. Because the repository is unreleased, revise the Logger format directly before release rather than adding compatibility shims for development formats.
- Application data is plaintext in local persistence and synchronized Storage. OIDC authenticates access but does not encrypt Logger content. Do not add vault encryption, master passwords, key wrapping, or key-recovery workflows.
- Reuse ApplicationSdk automatic SQL attachment and the equivalent public File System synchronization seam, including status reporting, detach behavior, guarded restore, merge, and publication recovery. Extend only the existing public offline-first packages and SDK adapters when a browser File System attachment seam is missing. Signing out must not delete local Logger data.
- Logger must not implement Device Selection, Management policy, a second identity model, an application-specific socket protocol, Logger-specific File System reconciliation, or a second reconciliation implementation.

### Attachment storage and synchronization gate

- Logger image bytes belong in the offline-first `@ofsdk/file-system` Resource, not in SQL blobs. Before building the full image UI, qualify a realistic photo history through the public offline-first SQL, File System, and SDK/Storage adapter seams. The test corpus must include at least 100 MiB of compressed image content.
- The gate must pass initial upload, clean-profile restore, an incremental image addition, offline edit merge, reopen from OPFS/IndexedDB, and correct handling of an Entry whose SQL metadata arrives before its File System content.
- The implementation may extend the public File System wrapper, SDK, or Storage adapter to expose the existing offline-first synchronization behavior. It must not copy image bytes into SQL, invent Logger-specific transport, silently omit images from restore, hide the failure, store only remote URLs, or present the server-authoritative Storage collection as an offline Attachment store.

## Testing Decisions

### Test seams

- Use the public Logger browser UI as the primary test seam, with the real Svelte application, real SQL WASM, IndexedDB, OPFS where applicable, and production service worker. Drive behavior through visible controls and assert externally visible history, restored data, and errors.
- Use the same public UI against a real local unified owner composition for sign-in, synchronization, clean-profile restore, and offline merge. This is the highest seam and follows the Password Manager real-backend Chromium acceptance pattern.
- Use the public domain Reminder Schedule interface for exhaustive recurrence matrices. Testing every daylight-saving and month-end case through timers would be slow without improving the user-workflow qualification.
- Use the existing public offline-first SQL Database, File System, and SDK/Storage attachment interfaces for the Attachment synchronization gate. Do not test Logger-specific SQL tables, File System paths, or private store helpers at this seam.

### External behavior tests

- Creating each Template produces its specified fields and defaults; editing one created Log does not mutate the Template or another Log.
- Dynamic Entry forms enforce external validation behavior for every field type, required state, numeric limits, unit options, and image counts.
- Fixed and selectable units survive create, edit, reload, synchronization, and restore. Changing a unit leaves the amount unchanged.
- Archiving a field preserves old Entry values, and replacing a field does not reinterpret historical data.
- Adding a required field does not make existing history unreadable.
- A user can add scheduled and unscheduled Entries, multiple Entries in one period, and identical timestamps without schedule-related rejection.
- Entry editing and confirmed deletion behave the same after reload and synchronization.
- Image create, preview, caption, edit, remove, reload, upload, restore, and offline merge retain consistent Entries and content. Failed imports produce no partial visible Attachment.
- A restored or converging Entry with missing File System content displays a bounded pending/unavailable state and recovers when content arrives; it does not corrupt or delete the Entry.
- Meals acceptance covers several Entries on one day, a summary, and switching among day, week, month, and ungrouped history without record changes.
- Summaries remain visible under each grouping and retain their occurrence instants after time-zone or grouping changes.
- Offline browser acceptance creates data, reloads offline, reopens the production application, and continues local CRUD without identity or services.
- Real-backend acceptance covers first upload, changed remote content after edits, clean-profile restore, independent offline changes, merge, sync status, and sign-out without local deletion.
- The Attachment gate uses offline-first File System content and a corpus larger than 100 MiB. It records actual limits if it fails. A successful small-image test is not sufficient.

### Recurrence and notification tests

- Cover daily intervals, selected weekdays, selected month days, leap years, month lengths, start/end dates, offsets, and first-weekday behavior.
- Cover daylight-saving gaps and repeated local times in named IANA zones. Assert the specified gap and overlap behavior and consistent next-occurrence results.
- Assert that Entry creation never changes future reminder occurrences.
- Assert that closed periods do not create a backlog and that reload or a late timer cannot deliver one occurrence twice in the same browser.
- Cover unsupported, default, granted, and denied Notification permission states. Permission denial must not affect logging.
- Use a controlled browser clock and the browser Notification adapter for reminder tests. Do not claim qualification of operating-system notification presentation, closed-browser delivery, exact timing, or browsers not exercised by the suite.

### Checks and qualification

- Run Logger's focused unit tests, browser tests, check, lint, and production build.
- Run affected dependent package checks when changing shared composition or SDK consumption.
- Run real unified composition tests when adding Logger registration or changing identity, Storage, Device, or synchronization behavior.
- Record browser and platform limits explicitly. Unit tests, mounted routes, or a successful SDK attach alone do not qualify synchronization or notification delivery.

## Out of Scope

- Closed-browser reminders, Web Push, native notifications, exact alarms, or a server-side reminder scheduler.
- Application-level encryption, master passwords, key management, encrypted export, or key recovery.
- Automatic unit conversion or derived unit arithmetic.
- Cron, RRULE, multiple independent Reminder Schedules per Log, or calendar-integration protocols.
- Required logging cadence, Entry quotas, streaks, overdue state, schedule completion, or automatic empty Entries.
- User-authored reusable Templates, Template sharing, or live Template updates.
- Cross-User sharing, folder ACLs, collaborative Logs, or public publishing.
- Charts, trends, medical analysis, dietary analysis, or recommendations.
- Native desktop or mobile packaging and browser-extension targets.
- Original-resolution photo archival or a general-purpose media gallery.
- Logger-specific File System transport or reconciliation. Required File System synchronization belongs behind the existing public offline-first package and SDK adapter seams.

## Further Notes

- Plaintext is an explicit product decision. The selected Storage operator can read Logger content and images; users must not infer encryption from OIDC or HTTPS.
- Running-app reminders are best-effort. The UI must describe this limit without weakening the usefulness of in-app next-reminder information.
- Image content belongs to the offline-first File System; record data and Attachment references belong to SQL. Attachment scale is the remaining technical risk, not a request for more product discovery. The implementation must execute the defined gate before building a large UI around an unqualified synchronization path.
- This specification describes a new application, not current repository support.

## Comments

- Work status: all Logger tickets are resolved on `logger`. The offline Chromium workflow covers all five Templates, field and choice lifecycle, history views, Summaries, running-app reminders, and disabled default reminders. Signed-in Storage restores photos after the source browser closes, merges disjoint offline additions, and passes the >100 MiB JPEG corpus gate. Final qualification in ticket 12 records the exercised Chromium and local unified Node only. This does not change the target contract.
