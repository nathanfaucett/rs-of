# Logger

Logger is an offline-first personal log for Diary, Meals, Walks, Kick Counts, and Bowel Movements. Create a Log without signing in, then add timestamped Entries, images, and Summaries. History can group records by day, week, or month without changing them.

Run `pnpm frontend:prepare` from the repository root, then `pnpm --filter @ofsdk/logger dev`. Open the URL that Portless prints. Use `pnpm --filter @ofsdk/logger test:offline` to check the production build and offline workflows in Chromium.

## Navigation

- **Logs** shows your existing logs. Select one to view its history and add entries or summaries.
- **New Log** creates a log from a template or from scratch. You can change its fields and reminder schedule in **Log Settings**.
- **Settings** controls account synchronization, direct device sync, and notifications for this browser. Log schedules do not enable browser notifications automatically.

## Device settings

Open **Settings → Devices**. No account or unlocked Log is required. The signaling URL defaults to the Unified server path. Set and save the same trusted [signaling URL](../../services/signaling-server/README.md) on both devices. Use the same Logger web address on both devices. Use a different browser profile or browser for the second Device. Tabs in one browser profile share one Device identity and cannot pair with each other.

- On the first device, **Create invitation**. On the second device, scan the QR code in Settings or open the link. Compare the displayed fingerprint against the other device's public key. Confirm on the first device, then confirm on the second. Invitations expire after five minutes. Create a new invitation after a disconnect. If only one device confirmed, its approval stays until removed.
- To approve a device on this browser only, paste its public key, review the fingerprint, and confirm. Labels and approvals stay local. You can remove an offline device. If a removal cannot be saved, the current tab blocks that key and asks you to retry. Reopen other tabs to pick up saved changes.
- To select a discovery Room, generate a phrase or enter an existing 12-word Room phrase. Copy a new phrase before saving. Enter the same phrase on the other device.

The application SDK peer store keeps a nonextractable Ed25519 device identity in origin-local IndexedDB. Clearing browser site data removes the device identity and approvals. Pairing does not create a Log, add an Installation Device, or attach a store.

### Direct Logger sync

On both devices, select the same Room and approve the other device. Select **Allow Logger sync** to bind the local Logger database and attachment File System to that Room. Room selection and device approval alone do not share data. This choice applies to all Logs and image files in this profile. It persists after restart and does not permit a Room change or attach signed-in Storage. A database already set to Storage cannot switch to direct sync. There is no fallback or automatic transfer between modes. Records and image files report their own status on their own connections. A Logger database with retained history can still bind to a Room. Password Manager refuses this for a database without known local provenance, because it has an encrypted backup and import path. Logger has neither, so its provenance rule stays open.

Select **Sync Logger** next to an approved device. Keep Logger open on the other device. To restore on a clean profile, approve both devices and allow direct sync in the same Room before you create Logs. You can also use the QR code and invitation link for pairing.

To test QR device linking against the local signaling service, prepare the frontend dependencies, install Playwright Chromium, build the signaling server, and run:

```sh
cargo build --locked -p signaling-server
pnpm --filter @ofsdk/logger test:devices
```

This test serves the production build and signaling on loopback. It uses two isolated Chromium profiles to check QR pairing, Room consent, Log record synchronization, and image content delivery. It does not qualify native, WAN, or signed-in Storage workflows.

- Logger keeps records in the local `logger` SQL database and image bytes in the local `logger-attachments` File System. Sign-out does not erase either. Clearing browser site data can remove local data.
- Sign in to a configured Node to synchronize SQL records and image files through Storage. Records and images report status separately. Direct device sync is separate from signed-in Storage; one browser profile cannot use both at the same time. If a record arrives before its image, Logger shows a pending or unavailable message and retries the read after image sync. Use `pnpm --filter @ofsdk/logger test:sync` to exercise the signed-in workflows in Chromium.
- Logger does not encrypt application data. OIDC controls access; the Storage operator can read synchronized records and images.
- Reminder schedules do not restrict logging. Enable browser notifications explicitly in each browser. Delivery is best effort while Logger is open. There are no closed-browser alerts, exact alarms, or push notifications.
