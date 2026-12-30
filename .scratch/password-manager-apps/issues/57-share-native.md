# 57. Share from native apps

Status: ready-for-agent

Blocked by: [25](25-android-sync.md), [32](32-ios-sync.md), [56](56-share-direct.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A desktop or mobile User invites, accepts, and sees who has access.

## Acceptance checks

- [ ] Direct and Storage shares can be created and accepted on desktop, Android, and iOS.
- [ ] The extension can accept a Storage share.
- [ ] Every client lists members and their access.
- [ ] Shared logins appear in OS autofill under the normal rules.
- [ ] A desktop and mobile test uses two people on both sync paths.

## Scope and non-goals

Implements the records from ticket 56.

## Current evidence

Shared-vault grants are managed only in the web app.
