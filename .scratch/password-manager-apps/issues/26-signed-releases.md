# 26. Sign, publish, and update each app

Status: ready-for-human

Blocked by: [05](05-desktop-app-and-native-store.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User install a trusted build and receive security updates.

## Acceptance checks

- [ ] The apps use the bundle ID `com.aicacia.passwordmanager`. The maintainer supplies the Apple and Google developer accounts, Windows signing identity, and extension store accounts.
- [ ] CI makes signed Linux, macOS (notarized), and Windows installers from a tag. Pull requests cannot read signing keys.
- [ ] Desktop builds update through signed Tauri update files. A downgraded or altered update is refused. The User can turn off the update check.
- [ ] Android builds go to a Play testing track and are also available as a signed APK. iOS builds go to TestFlight.
- [ ] Chrome, Edge, and Firefox packages go to their stores with correct permission reasons. The Safari extension ships in the Apple apps.
- [ ] Store privacy forms match the actual network behavior.
- [ ] The vault format freezes at the first release. The release checklist needs an explicit compatibility decision for each later format change.
- [ ] An update from the previous release keeps vaults, device keys, pairing, and autofill setup on each platform.
- [ ] `apps/password-manager/pages.json` and `docs/pages.md` list only downloads that exist.
- [ ] A security contact, a release checklist, and an emergency release procedure are documented.

## Scope and non-goals

The first release is a beta. A production claim needs ticket 27. Each platform can release when its own app ticket is complete. An agent can prepare CI and configuration; the maintainer owns accounts, keys, agreements, and store submission.

## Current evidence

Pages publishes the web app and an unpacked Chromium extension. No desktop or mobile installer is built.
