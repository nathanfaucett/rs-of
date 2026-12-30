# Logger

Use Logger to record personal Logs and images offline.

## Create a Diary Entry

Install the [development tools and workspace dependencies](../../README.md#development). Run these commands from the repository root:

```sh
pnpm frontend:prepare
pnpm --filter @ofsdk/logger dev
```

Open the URL that Portless prints in a disposable browser profile. Select **New Log**, then **Diary**. Select **Add Entry**, enter a test note, and select **Save Entry**. Reload the same URL and open Diary. The Entry remains in the history. This task needs no account.

Use the production build for offline reload checks. With Playwright Chromium installed, run `pnpm --filter @ofsdk/logger test:offline` from the repository root. Run `pnpm --filter @ofsdk/logger test:sync` for the Unified backend scenarios, including image sync. Stop the development server with Ctrl+C.

## Restore an Entry with an image

Use the [local Installation setup](../../README.md#local-backend). Open **Settings** in Logger, set the **Node URL** to your ready Unified Node, and sign in. Create a **Meals** Log for this check. Open **Add Entry**, select **Add image**, choose a disposable image, and save. Wait for **Synced**.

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
- **Settings** controls account synchronization, direct device sync, and notifications for this browser. The **Node URL** there is the Node this browser signs in to; it is checked against the Node health endpoints before it is saved, and the same check runs when the app restores its sign-in on load and reports a notification when the Node does not answer. Log schedules do not enable browser notifications automatically.

## Device settings

Open **Settings → Devices**. No account or unlocked Log is required. Use the same Logger web address on both devices. Use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- Select **Add a device**. On your other device, scan the QR code or open the invite link. On the first device, check the device code, keep or edit the suggested name, and select **Confirm device**. Pairing shares a short device label, such as Linux desktop or Android phone, not the full browser identifier. Keep the invite private. It expires after 5 minutes. The link does not contain the 12-word sync code. The inviting device sends it encrypted after you confirm the other device. If the other browser uses a different code, it asks before switching sync chains. The app host can still see any connection server credentials in the link.
- To enter a code without an invitation, open **Use a sync code instead**. Joining by code does not approve devices. The invitation handles both setup and approval.
- Navigation shows a cloud for Storage and a two-way arrow for direct sync. Settings shows the workspace and separate results for records and images. To resume server sync, open **Sync code and reset options** and select **Turn off device sync**. Sign in if needed. The cloud and direct sync indicators report **Synced** when both records and images report a completed round for the active sign-in or Room and neither reports newer work or an error. This reports recorded sync progress. If either part fails, the cloud status names the part that still needs sync. You can keep editing local Logs.
- To approve a device on this browser only, open **Advanced connection settings → Manual device approval**, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- Open **Device options** to see its device code, rename it on this device, or remove it. **Connected** means the devices have an authenticated connection for an exchange. When there is no connection, the list reports Room presence from the signaling server. This report is only a hint and does not affect approval. Approved devices exchange records and image files on their own; there is no sync button.
- If the signaling server is missing or does not answer, **Advanced connection settings** opens. Save a working **Signaling URL** to start device sync, or join with an invitation that supplies its own URL. If you join by typing a sync code instead of using an invitation, save the same URL on the second device. Enter the server's base URL, including its mount path if present, for example `wss://signal.example.com` for standalone or `wss://node.example.com/signaling` for Unified; the client appends the WebSocket path itself. If the server requires credentials, enter them in the **Username** and **Password** fields; they are saved in this browser profile. Saved URLs are checked with a test join before they are saved. A build that names a Unified Node suggests that Node's origin with `/signaling`; a build without a configured Node origin suggests nothing and asks for your own. You can also use your own [signaling service](../../services/signaling-server/README.md). While the signaling server does not answer, the Devices page says so, because Rooms cannot meet without it.

The application SDK peer store keeps a nonextractable Ed25519 device identity in origin-local IndexedDB, and each application keeps its sync code words locally. Clearing browser site data removes the device identity, approvals, and sync code. Pairing does not create a Log, add an Installation Device, or attach a store.

### Direct Logger sync

On both devices, use the same sync code and approve the other device. **Create a new room** or **I have a sync code** binds the local Logger database and attachment File System to that Room at the same time. Room selection and device approval alone do not share data. This choice applies to all Logs and image files in the active local workspace. It persists after restart. To move this profile to a different Room, confirm **Start a new sync chain**. Logger keeps local Logs, images, and device approvals. Devices that stay in the old Room stop exchanging with this profile. Restart does not revoke approvals or erase remote copies. To drop the Room from this browser profile only, confirm **Turn off device sync**: you can create a Room or join one with a sync code again, and local data and device approvals stay.

Logger closes old Room transports and waits for local record and image exchanges to settle before it commits the new binding. The first Room claim also waits for Storage exchanges in all Logger tabs to stop. A failed write wakes the tabs so they can resume the binding that is still saved. Browser tabs use Web Locks to enforce this order and BroadcastChannel to ask other tabs to stop. Use an updated Logger in all tabs. If a tab does not stop, close other Logger tabs and retry. A failed commit leaves the old binding in place. After commit, the new code is available in Devices even if sync setup needs repair. Retry setup or reload to apply the same binding and code.

Logger saves the code with the Room binding. Open tabs can read it without reloading. Logger does not migrate bindings from older development builds. An unsupported binding stops sync without deleting Logs or images; use a separate browser profile to start fresh. A signed-in profile can choose a Room; direct sync then replaces Storage exchange for that profile. A Logger database with retained history can bind to a Room.

Sync is automatic. Both devices keep Logger open; approved devices connect on their own while both share the Room, and each reconnect, new Room presence, or local write wakes the exchange again. To restore on a clean profile, approve both devices and use the same sync code on both before you create Logs. You can also use the QR code and invitation link for pairing.

To test QR device linking against the local signaling service, prepare the frontend dependencies, install Playwright Chromium, build the signaling server, and run:

```sh
cargo build --locked -p signaling-server
pnpm --filter @ofsdk/logger test:devices
```

This test serves the production build and signaling on loopback. It uses two isolated Chromium profiles to check QR pairing, Room consent, Log record synchronization, and image content delivery. It does not qualify native, WAN, or signed-in Storage workflows.

- Logger keeps each account's local records and image bytes in a paired SQL Database and File System workspace recorded in origin-local IndexedDB (`logger-workspaces`). Before the first sign-in, Logger uses the unclaimed default `logger` database and `logger-attachments` File System, so local editing works offline. The first account that signs in claims that unclaimed workspace and syncs it with its Storage Resources (`logger` and `logger-attachments`). Sign-out keeps the active account's workspace open and editable offline; those edits stay in that account's workspace until that account signs back in. Signing in with a different account switches to a separate local workspace (`logger-<hash>` and `logger-attachments-<hash>`) while still syncing against that account's canonical `logger` and `logger-attachments` Resources in Storage, so one account's local logs and images are never attached to another account. Returning to a previous account switches back to its persisted workspace immediately, and Settings shows the active signed-in account, signed-out workspace owner, and account-switch notices. Clearing browser site data can remove local data.
- Removing an image, Entry, or Log commits the record change and a durable removal intent together, then retires each image path through the File System owner. The Logs page shows pending cleanup. Logger keeps the intent until the File System retires the image path. Reopen Logger or select **Try again** to resume interrupted cleanup. Logger accepts only its current persisted format and does not migrate it; an older local database needs fresh storage.
- Sign in to a configured Node to synchronize SQL records and image files through Storage. Each account syncs against its canonical `logger` SQL Resource and `logger-attachments` File System Resource in its own Storage namespace. Local changes wake their own Storage exchange. While Logger is visible, one app timer checks for remote record and image changes each minute. Logger also checks when it returns to the foreground or reconnects. An unchanged check does not exchange records or images. Logger reports **Synced** when record and image exchanges have both succeeded for the current sign-in and neither has newer work or an error. The Sync Server panel shows which data needs sync after an error. Direct device sync is independent from signed-in Storage, but one browser profile keeps one data scope: choosing a Room stops Storage exchange for that profile, and the Sync Server panel shows how to reset the Room binding before signing in. If the peer store fails, unbound profiles can still synchronize records through Storage; image sync needs the peer identity. If a record arrives before its image, Logger shows that the image is waiting for sync and checks again after image sync. If the image store is busy or a read fails, the placeholder gives recovery steps. Images with local bytes open offline. Use `pnpm --filter @ofsdk/logger test:sync` to exercise the signed-in workflows in Chromium.
- Logger does not encrypt application data. OIDC controls access; the Storage operator can read synchronized records and images.
- Reminder schedules do not restrict logging. Enable browser notifications explicitly in each browser. Delivery is best effort while Logger is open. There are no closed-browser alerts, exact alarms, or push notifications.
