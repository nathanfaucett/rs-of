# Logger

Logger is an offline-first personal log for Diary, Meals, Walks, Kick Counts, Bowel Movements, and Sick Tracker. Create a Log without signing in, then add timestamped Entries, images, and Summaries. History can group records by day, week, or month without changing them. Each group shows its images in a grid, with the time and other Entry values below the images; an image with no other caption keeps the Entry's notes, and an Entry without notes shows no notes block; the ungrouped list keeps one card per Entry. Summaries and Entries without images stay in rows. Select an image or Entry to open its details, where you can edit or delete it. Select a Summary to view, edit, or delete it. Every Entry row and image tile also has its own **Delete entry** action. Each group header has **Add Summary**; the new Summary starts at the first instant of that group.

**Sick Tracker** opens a Patient configuration and Field preview. Baby, Child, and Adult create Logs named **Sick Baby**, **Sick Child**, and **Sick Adult**. Templates without configuration still create immediately.

All Sick Tracker Fields are optional. Common Fields are Temperature (Fahrenheit or Celsius), Medicine (Acetaminophen (Tylenol), Ibuprofen (Advil, Motrin), or Other), Dose (milligrams or milliliters), Liquids (milliliters or fluid ounces), and short Notes. Use Notes for other medicine details. **Ate food?** is a Yes/No Field that defaults to No.

Sick Baby adds Diapers, Temp taken choices of Rectal, Armpit, Forehead, or Ear, and Liquid type choices of Breast milk, Formula, Water, or Other. Sick Child has Temp taken choices of Oral, Ear, Forehead, or Armpit and Liquid type choices of Water, Milk, Juice, or Other; it has no Diapers Field. Sick Adult has Temp taken choices of Oral, Ear, or Forehead and omits Diapers and Liquid type. Each Log uses day-grouped history and starts without a reminder schedule.

An image field offers **Take photo** and **Add image**. Take photo asks the device camera for one picture and hints at the rear camera where the browser supports it. Both paths use the same resize, compression, offline storage, and synchronization.

A time-label field names each Entry from its time, so a meal reads as Breakfast, Lunch, Dinner, and such. You set the labels and their local start times in **Log Settings**. The Entry shows the label of the latest slot that starts at or before its time, in the Log's time zone; a time before the first slot uses the last label. The label is never stored, so correcting the Entry time renames the Entry. Meals starts with Breakfast, Snack (am), Lunch, Snack (pm), Dinner, Snack (evening), and Late night, so a late-night snack and one taken after midnight both read as Late night.

Run `pnpm frontend:prepare` from the repository root, then `pnpm --filter @ofsdk/logger dev`. Open the URL that Portless prints. Use `pnpm --filter @ofsdk/logger test:offline` to check the production build and offline workflows in Chromium.

## Navigation

- **Logs** shows your existing logs. Select one to view its history and add entries or summaries.
- **New Log** opens a dialog to create a log from a template or from scratch. You can change its fields and reminder schedule in **Log Settings**.
- On a log's history, **Add Entry** or **Add First Entry** opens a form. To change an entry, select it and choose **Edit** in its details.
- **Settings** controls account synchronization, direct device sync, and notifications for this browser. The **Node URL** there is the Node this browser signs in to; it is checked against the Node health endpoints before it is saved, and the same check runs when the app restores its sign-in on load and reports a notification when the Node does not answer. Log schedules do not enable browser notifications automatically.

## Device settings

Open **Settings → Devices**. No account or unlocked Log is required. Use the same Logger web address on both devices. Use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- Under **Your room**, choose **Create a new room**. This creates a private 12-word sync code, saves it on this device, turns direct sync on for this browser profile, and shows the Room name. Direct device sync is never disabled: you can create or join a Room while you are signed in to a Sync Server. In that case the page says that the Room replaces server sync for this profile. Give the code to your other device: read the words out, or create an invitation and let the other device scan the QR code or open the link. The code never reaches the signaling service, which sees only the Room ID. Name the Room so you can see which chain you are in at a glance. Direct device sync is never disabled: you can create or join a Room while you are signed in to a Sync Server. In that case the page says that the Room replaces server sync for this profile. Give the code to your other device: read the words out, or create an invitation and let the other device scan the QR code or open the link. The code never reaches the signaling service, which sees only the Room ID.
- On the other device, choose **I have a sync code**, enter the same 12 words, and choose **Join this room**. Scanning an invitation link adopts the same code without typing it. Only the device that created the invitation compares the fingerprint and approves the new device. Invitations expire after five minutes; create a new one after a disconnect.
- Sync status is a small icon with a short title: a cloud for the signed-in Storage backup and a two-way arrow for direct device sync.
- To approve a device on this browser only, open **Add a device with its key**, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- The device list shows a fingerprint per approved device with its Room presence and connection state. Presence is an unverified hint, not a connection or an approval. Approved devices exchange records and image files on their own; there is no sync button.
- Save the same trusted **Signaling URL** at the top of **Devices** on both devices before you set up sync. Enter the server's base URL, without any path, for example `wss://signal.example.com`; the client appends the WebSocket path itself. If the server requires credentials, enter them in the **Username** and **Password** fields; they are saved in this browser profile only. Saved URLs are checked with a test join before they are saved. The suggested URL points to the Unified server. You can also use your own [signaling service](../../services/signaling-server/README.md).

The application SDK peer store keeps a nonextractable Ed25519 device identity in origin-local IndexedDB, and each application keeps its sync code words locally. Clearing browser site data removes the device identity, approvals, and sync code. Pairing does not create a Log, add an Installation Device, or attach a store.

### Direct Logger sync

On both devices, use the same sync code and approve the other device. **Create a new room** or **I have a sync code** binds the local Logger database and attachment File System to that Room at the same time. Room selection and device approval alone do not share data. This choice applies to all Logs and image files in this profile. It persists after restart. To move this profile to a different Room, confirm **Start a new sync chain**. Logger keeps local Logs, images, and device approvals. Devices that stay in the old Room stop exchanging with this profile. Restart does not revoke approvals or erase remote copies. To drop the Room from this browser profile only, confirm **Reset sync chain**: you can create a Room or join one with a sync code again, and local data and device approvals stay.

Logger closes old Room transports and waits for local record and image exchanges to settle before it commits the new binding. The first Room claim also waits for Storage exchanges in all Logger tabs to stop. A failed write wakes the tabs so they can resume the binding that is still saved. Browser tabs use Web Locks to enforce this order and BroadcastChannel to ask other tabs to stop. Use an updated Logger in all tabs. If a tab does not stop, close other Logger tabs and retry. A failed commit leaves the old binding in place. After commit, the new code is available in Devices even if sync setup needs repair. Retry setup or reload to apply the same binding and code.

A Room claim or restart saves the code and revision with the local binding. Open Logger tabs can read that code without reloading. Existing bindings and local data remain in place; no migration or wire protocol change is needed. A signed-in profile can choose a Room; direct sync then replaces Storage exchange for that profile. Storage sign-in does not start while a Room is bound. If the peer store fails, unbound profiles can still synchronize records through Storage; image sync needs the peer identity. Records and image files report their own status on their own connections. A Logger database with retained history can still bind to a Room. Password Manager refuses this for a database without known local provenance, because it has an encrypted backup and import path. Logger has neither, so its provenance rule stays open.

Sync is automatic. Both devices keep Logger open; approved devices connect on their own while both share the Room, and each reconnect or new Room presence wakes the exchange again. To restore on a clean profile, approve both devices and use the same sync code on both before you create Logs. You can also use the QR code and invitation link for pairing.

To test QR device linking against the local signaling service, prepare the frontend dependencies, install Playwright Chromium, build the signaling server, and run:

```sh
cargo build --locked -p signaling-server
pnpm --filter @ofsdk/logger test:devices
```

This test serves the production build and signaling on loopback. It uses two isolated Chromium profiles to check QR pairing, Room consent, Log record synchronization, and image content delivery. It does not qualify native, WAN, or signed-in Storage workflows.

- Logger keeps records in the local `logger` SQL database and image bytes in the local `logger-attachments` File System. Sign-out does not erase either. Clearing browser site data can remove local data.
- Removing an Entry, a Summary's images, or a Log commits the record change and a durable removal intent together, then retires each image path through the File System owner. The Logs page shows pending image cleanup while it finishes. Logger accepts only its current persisted format and does not migrate it; an older local database needs fresh storage.
- Sign in to a configured Node to synchronize SQL records and image files through Storage. Records and images report status separately. Direct device sync is independent from signed-in Storage, but one browser profile keeps one data scope: choosing a Room stops Storage exchange for that profile, and Storage sign-in does not start while a Room is bound. If the peer store fails, unbound profiles can still synchronize records through Storage; image sync needs the peer identity. If a record arrives before its image, Logger shows a pending or unavailable message and retries the read after image sync. Use `pnpm --filter @ofsdk/logger test:sync` to exercise the signed-in workflows in Chromium.
- Logger does not encrypt application data. OIDC controls access; the Storage operator can read synchronized records and images.
- Reminder schedules do not restrict logging. Enable browser notifications explicitly in each browser. Delivery is best effort while Logger is open. There are no closed-browser alerts, exact alarms, or push notifications.
