# 25. Pair and sync Android

Status: ready-for-agent

Blocked by: [06](06-staging-mobile.md), [17](17-desktop-storage-sync.md), [20](20-desktop-direct-sync.md), [23](23-android-local-vault.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

An Android User scans a code and gets all vaults through direct sync or a Sync Server.

## Acceptance checks

- [ ] Camera pairing, typed code, and system browser sign-in work.
- [ ] Android converges with web and desktop on both sync paths.
- [ ] The app syncs when it opens and through constrained background work. The UI does not promise continuous sync.
- [ ] Network change, sleep, and process death do not lose edits.
- [ ] One physical device passes on Wi-Fi and through a relay on a mobile network.

## Scope and non-goals

The relay check needs ticket 21 and can close after it.

## Current evidence

No native Password Manager app exists.
