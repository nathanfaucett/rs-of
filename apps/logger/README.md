# Logger

Logger is an offline-first personal log for Diary, Meals, Walks, Kick Counts, and Bowel Movements. Create a Log without signing in, then add timestamped Entries, images, and Summaries. History can group records by day, week, or month without changing them; every grouping shows the images of its group in one grid, and the time and the row actions sit on the image itself. A day group labels each image with its time, a week group with its day, and a month group with its day; the ungrouped list keeps one card per Entry. Each group header carries **Add Summary**, and the new Summary starts at the first instant of that group. Summaries and Entries without images stay rows, and each long note sits behind a note icon that opens it. Row actions such as **Edit**, **Delete**, **Remove**, **Add image**, and **Take photo** are icon buttons with tooltips.

An image field offers **Take photo** and **Add image**. Take photo asks the device camera for one picture and hints at the rear camera where the browser supports it. Both paths use the same resize, compression, offline storage, and synchronization.

A time-label field names each Entry from its time, so a meal reads as Breakfast, Lunch, Dinner, and such. You set the labels and their local start times in **Log Settings**. The Entry shows the label of the latest slot that starts at or before its time, in the Log's time zone; a time before the first slot uses the last label. The label is never stored, so correcting the Entry time renames the Entry. Meals starts with Breakfast, Snack (am), Lunch, Snack (pm), Dinner, and Snack (evening).

Run `pnpm frontend:prepare` from the repository root, then `pnpm --filter @ofsdk/logger dev`. Open the URL that Portless prints. Use `pnpm --filter @ofsdk/logger test:offline` to check the production build and offline workflows in Chromium.

## Navigation

- **Logs** shows your existing logs. Select one to view its history and add entries or summaries.
- **New Log** opens a dialog to create a log from a template or from scratch. You can change its fields and reminder schedule in **Log Settings**.
- On a log's history, **Add Entry**, **Add First Entry**, and the row **Edit** action open a dialog over the history. The day card stays visible while you record or change an entry, and Escape, Cancel, or the backdrop closes the dialog.
- **Settings** controls account synchronization, direct device sync, and notifications for this browser. Log schedules do not enable browser notifications automatically.

## Device settings

Open **Settings → Devices**. No account or unlocked Log is required. Use the same Logger web address on both devices. Use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- Under **Your room**, choose **Create a new room**. This creates a private 12-word sync code, saves it on this device, turns direct sync on for this browser profile, and shows the Room name. Direct device sync is never disabled: you can create or join a Room while you are signed in to a Sync Server. In that case the page says that the Room replaces server sync for this profile. Give the code to your other device: read the words out, or create an invitation and let the other device scan the QR code or open the link. The code never reaches the signaling service, which sees only the Room ID. Name the Room so you can see which chain you are in at a glance. Direct device sync is never disabled: you can create or join a Room while you are signed in to a Sync Server. In that case the page says that the Room replaces server sync for this profile. Give the code to your other device: read the words out, or create an invitation and let the other device scan the QR code or open the link. The code never reaches the signaling service, which sees only the Room ID.
- On the other device, choose **I have a sync code**, enter the same 12 words, and choose **Join this room**. Scanning an invitation link adopts the same code without typing it. Only the device that created the invitation compares the fingerprint and approves the new device. Invitations expire after five minutes; create a new one after a disconnect.
- Sync status is a small icon with a short title, one for records and one for image files.
- To approve a device on this browser only, open **Add a device with its key**, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- The device list shows a fingerprint per approved device with its Room presence and connection state. Presence is an unverified hint, not a connection or an approval. Approved devices exchange records and image files on their own; there is no sync button.
- Save the same trusted **Signaling URL** at the top of **Devices** on both devices before you set up sync. The suggested URL points to the Unified server. You can also use your own [signaling service](../../services/signaling-server/README.md). If it requires credentials, save them in the URL as `wss://username:password@signal.example.com/v1/ws`; the URL and credentials stay in this browser profile's local settings.

The application SDK peer store keeps a nonextractable Ed25519 device identity in origin-local IndexedDB, and each application keeps its sync code words locally. Clearing browser site data removes the device identity, approvals, and sync code. Pairing does not create a Log, add an Installation Device, or attach a store.

### Direct Logger sync

On both devices, use the same sync code and approve the other device. **Create a new room** or **I have a sync code** binds the local Logger database and attachment File System to that Room at the same time. Room selection and device approval alone do not share data. This choice applies to all Logs and image files in this profile. It persists after restart. To move this profile to a different Room, use **Start a new sync chain**, which leaves the current Room and its approved devices. A signed-in profile can choose a Room: the page says that server sync for this profile stops and the Room takes over its data. Sign-in to Storage does not start while a Room is bound. A signed-in profile can choose a Room: the page says that server sync for this profile stops and the Room takes over its data. Sign-in to Storage does not start while a Room is bound. Records and image files report their own status on their own connections. A Logger database with retained history can still bind to a Room. Password Manager refuses this for a database without known local provenance, because it has an encrypted backup and import path. Logger has neither, so its provenance rule stays open.

Sync is automatic. Both devices keep Logger open; approved devices connect on their own while both share the Room, and each reconnect or new Room presence wakes the exchange again. To restore on a clean profile, approve both devices and use the same sync code on both before you create Logs. You can also use the QR code and invitation link for pairing.

To test QR device linking against the local signaling service, prepare the frontend dependencies, install Playwright Chromium, build the signaling server, and run:

```sh
cargo build --locked -p signaling-server
pnpm --filter @ofsdk/logger test:devices
```

This test serves the production build and signaling on loopback. It uses two isolated Chromium profiles to check QR pairing, Room consent, Log record synchronization, and image content delivery. It does not qualify native, WAN, or signed-in Storage workflows.

- Logger keeps records in the local `logger` SQL database and image bytes in the local `logger-attachments` File System. Sign-out does not erase either. Clearing browser site data can remove local data.
- Sign in to a configured Node to synchronize SQL records and image files through Storage. Records and images report status separately. Direct device sync is independent from signed-in Storage, but one browser profile keeps one data scope: choosing a Room stops Storage exchange for that profile, and Storage sign-in does not start while a Room is bound. If a record arrives before its image, Logger shows a pending or unavailable message and retries the read after image sync. Use `pnpm --filter @ofsdk/logger test:sync` to exercise the signed-in workflows in Chromium.
- Logger does not encrypt application data. OIDC controls access; the Storage operator can read synchronized records and images.
- Reminder schedules do not restrict logging. Enable browser notifications explicitly in each browser. Delivery is best effort while Logger is open. There are no closed-browser alerts, exact alarms, or push notifications.
