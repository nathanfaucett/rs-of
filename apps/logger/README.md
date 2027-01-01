# Logger

Use Logger to record personal Logs and images offline.

## Create a Diary Entry

Install the [development tools and workspace dependencies](../../README.md#development). Run these commands from the repository root:

```sh
pnpm frontend:prepare
pnpm --filter @ofsdk/logger dev
```

Open the URL that Portless prints in a disposable browser profile. Select **New Log**, then **Diary**. Select **Add Entry**, enter a test note, and select **Save Entry**. Reload the same URL and open Diary. The Entry remains in the history. This task needs no account.

The offline suite serves the static production build and checks startup with an empty HTTP cache. With Playwright Chromium installed, run `pnpm --filter @ofsdk/logger test:offline` from the repository root. Run `pnpm --filter @ofsdk/logger test:sync` for the Unified backend scenarios, including image sync. Before that command, run `pnpm exec portless proxy start --port 1355`. If ports 18430–18432 are busy, set `OF_SYNC_PORT_BASE` to a free range. Stop the development server with Ctrl+C.

## Restore an Entry with an image

Use the [local Installation setup](../../README.md#local-backend). Open **Settings** in Logger, set the **Sync Server URL** to your ready Unified Node, and sign in. Create a **Meals** Log for this check. Open **Add Entry**, select **Add image**, choose a disposable image, and save. Wait for **Synced**.

In a clean browser profile, open the same Logger URL and sign in to the same Node and account. Open the Log and check that the Entry and its image appear. Keep the original profile until you confirm both. Logger stores records in SQL and image bytes in a File System Resource.

## Logs and Entries

Logger is an offline-first personal log for Diary, Meals, Walks, Kick Counts, Bowel Movements, and Sick Tracker. Create a Log without signing in, then add timestamped Entries, images, and Summaries. History can group records by day, week, or month without changing them. Each group shows its images in a grid, with the time and other Entry values below the images; an image with no other caption keeps the Entry's notes, and an Entry without notes shows no notes block; the ungrouped list keeps one card per Entry. Summaries and Entries without images stay in rows. Select an image or Entry to open its details, where you can edit or delete it. Select a Summary to view, edit, or delete it. Every Entry row and image tile also has its own **Delete entry** action. Each group header has **Add Summary**; the new Summary starts at the first instant of that group.

**Sick Tracker** opens a Patient configuration and Field preview. Baby, Child, and Adult create Logs named **Sick Baby**, **Sick Child**, and **Sick Adult**. Templates without configuration still create immediately.

All Sick Tracker Fields are optional. Common Fields are Temperature (Fahrenheit or Celsius), Medicine (Acetaminophen (Tylenol), Ibuprofen (Advil, Motrin), or Other), Dose (milligrams or milliliters), Liquids (milliliters or fluid ounces), and short Notes. Use Notes for other medicine details. **Ate food?** is a Yes/No Field that defaults to No.

Sick Baby adds Diapers, Temp taken choices of Rectal, Armpit, Forehead, or Ear, and Liquid type choices of Breast milk, Formula, Water, or Other. Sick Child has Temp taken choices of Oral, Ear, Forehead, or Armpit and Liquid type choices of Water, Milk, Juice, or Other; it has no Diapers Field. Sick Adult has Temp taken choices of Oral, Ear, or Forehead and omits Diapers and Liquid type. Each Log uses day-grouped history and starts without a reminder schedule.

An image field offers **Take photo** and **Add image**. Take photo asks the device camera for one picture and hints at the rear camera where the browser supports it. Both paths use the same resize, compression, offline storage, and synchronization.

If an Entry save is unconfirmed, use the same form to check the stored Entry.
Logger keeps new image bytes and checks their references and local revisions
before it confirms the save.

A time-label field names each Entry from its time, so a meal reads as Breakfast, Lunch, Dinner, and such. You set the labels and their local start times in **Log Settings**. The Entry shows the label of the latest slot that starts at or before its time, in the Log's time zone; a time before the first slot uses the last label. The label is never stored, so correcting the Entry time renames the Entry. Meals starts with Breakfast, Snack (am), Lunch, Snack (pm), Dinner, Snack (evening), and Late night, so a late-night snack and one taken after midnight both read as Late night.

Open tabs update records from the same workspace while offline. One tab at a
time owns the workspace's image storage. If another tab owns it, you can still
use records. Close the owning tab and return to the waiting tab to retry image
reads.

## Navigation

- **Logs** shows your existing logs. Select one to view its history and add entries or summaries.
- **New Log** opens a dialog to create a log from a template or from scratch. You can change its fields and reminder schedule in **Log Settings**.
- On a log's history, **Add Entry** or **Add First Entry** opens a form. To change an entry, select it and choose **Edit** in its details.
- **Settings** controls account synchronization, direct device sync, and notifications for this browser. The **Sync Server URL** there is the Node this browser signs in to; it is checked against the Node health endpoints before it is saved, and the same check runs when the app restores its sign-in on load and reports a notification when the Node does not answer. Log schedules do not enable browser notifications automatically.

## Device settings

1. On each device, open **Settings → Devices**. Use the same Logger web address.
2. On the first device, select **Add a device**. On the other device, scan the QR code or open the invite link.
3. Compare the device codes and select **Confirm device** on the first device.

Approved devices in the same Room exchange records and image files while Logger is open on both. See [device pairing and direct sync](docs/devices.md) for codes, signaling servers, Room changes and the browser test.

## Accounts, storage and reminders

- Logger keeps each account's local records and image bytes in a paired SQL Database and File System workspace recorded in the `logger.local` KV database. Before the first sign-in, Logger uses the unclaimed default `logger.records` database and `logger.images` File System, so local editing works offline. The first account that signs in claims that unclaimed workspace and syncs it with its Storage Resources (`logger.records` and `logger.images`). Sign-out keeps the active account's workspace open and editable offline; those edits stay in that account's workspace until that account signs back in. Signing in with a different account switches to a separate local workspace (`logger.records.<hash>` and `logger.images.<hash>`) while still syncing against that account's canonical `logger.records` and `logger.images` Resources in Storage, so one account's local logs and images are never attached to another account. Returning to a previous account switches back to its persisted workspace immediately, and Settings shows the active signed-in account, signed-out workspace owner, and account-switch notices. Clearing browser site data can remove local data.
- Removing an image, Entry, or Log commits the record change and a durable removal intent together, then retires each image path through the File System owner. The Logs page shows pending cleanup. Logger keeps the intent until the File System retires the image path. Reopen Logger or select **Try again** to resume interrupted cleanup. Logger accepts only its current persisted format and does not migrate it; an older local database needs fresh storage.
- Sign in to a configured Node to synchronize SQL records and image files through Storage. Each account syncs against its canonical `logger.records` SQL Resource and `logger.images` File System Resource in its own Storage namespace. Local changes wake their own Storage exchange. While Logger is visible, one app timer checks for remote record and image changes each minute. Logger also checks when it returns to the foreground or reconnects. An unchanged check does not exchange records or images. Logger reports **Synced** when record and image exchanges have both succeeded for the current sign-in and neither has newer work or an error. The Sync Server panel shows which data needs sync after an error. Direct device sync is independent from signed-in Storage, but one browser profile keeps one data scope: choosing a Room stops Storage exchange for that profile, and the Sync Server panel shows how to reset the Room binding before signing in. If the peer store fails, unbound profiles can still synchronize records through Storage; image sync needs the peer identity. If a record arrives before its image, Logger shows that the image is waiting for sync and checks again after image sync. If the image store is busy or a read fails, the placeholder gives recovery steps. Images with local bytes open offline. Use `pnpm --filter @ofsdk/logger test:sync` to exercise the signed-in workflows in Chromium.
- Logger does not encrypt application data. OIDC controls access; the Storage operator can read synchronized records and images.
- Reminder schedules do not restrict logging. Enable browser notifications explicitly in each browser. Delivery is best effort while Logger is open. There are no closed-browser alerts, exact alarms, or push notifications.

## Record keys

The SQL engine generates UUIDv7 primary keys for logs, fields, entries, and
summaries. Logger reads each new ID with `RETURNING` and uses UUID columns for
references to those records. An Entry save with an unconfirmed commit checks the
returned ID; it does not insert another Entry.

Attachments keep app-assigned text keys. Logger uses the key to name and write
immutable image content before it commits the SQL reference. Deletion intents
use the same key to match attachments and deduplicate removals across replicas.

The initial migration changed in place. Reset Logger development data created
with the old schema, including synced Logger record data, before testing this
build. It does not migrate old databases or accept their history.
