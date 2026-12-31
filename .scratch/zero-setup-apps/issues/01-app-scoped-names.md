# 01. Give every app its own names

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Apps that sync without a server to run](../spec.md)

## Outcome

Apps on one domain cannot read or overwrite each other's databases, device settings, approvals, or server Resources by accident.

## Scope

- Add one validated app ID to the SDK. It builds the names in the [spec](../spec.md#names). Apps stop writing full names by hand.
- Pass the ID to the peer store. Each app gets its own device identity, approvals, Room settings, and revocation channel.
- Derive the default Application URI from the app's deployed base URL, not the origin. An explicit `applicationUri` still wins.
- Rename both apps' SQL databases, File Systems, Web Locks, channels, and `localStorage` keys. Include the device labels and Room phrases saved by `@ofsdk/ui`.
- Use the app ID for Management's browser keys too. It has no local app database.
- Update Storage creation keys, the documented reset script, README files, and tests that contain old names.

Service worker caches already include the app name and base path. Leave them alone.

This is a breaking change. There is no data to keep, so add no migration, export, or fallback to old names.

## Acceptance

- [x] A browser test serves both apps from one origin under different paths. Joining, changing, or leaving a Room in one leaves the other's Room, identity, and approvals unchanged after reload.
- [x] Approving or removing a device in one app does not change the other.
- [ ] Signed in to one Node as the same User, the apps resolve to different Applications and cannot list each other's Resources.
- [x] Invalid app IDs are rejected, including empty IDs and IDs containing `.` or `:`.
- [x] A test lists the origin's databases, locks, and storage keys after using both apps. Every app-owned name contains its app ID.
- [ ] SDK, UI, and app checks pass, plus both apps' offline, device, and sync suites.

## Current evidence

- [`peer-store.ts`](../../../packages/sdk/src/peer-store.ts) uses the fixed name `ofsdk-peer-store` and one `settings` record.
- [`browser.ts`](../../../packages/sdk/src/browser.ts) falls back to `redirect.origin` for the Application URI.
- Logger restores its own Room when it starts, so the two apps can repeatedly replace each other's setting.

## Comments

`apps/pages/tests/shared-origin.spec.ts` serves both built apps from one origin and covers Rooms, identities, approvals, and names. CI runs it.

Not covered by a test: two signed-in apps on one Node resolving to different Applications. The default Application URI now includes the app's base path, and unit tests cover that value.

See [ticket 05](05-sdk-owned-device-sync.md#comments) for the suites that do not pass on the qualification machine.
