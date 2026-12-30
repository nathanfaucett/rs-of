# 65. Release signed desktop builds

Status: ready-for-human

Blocked by: [12](12-desktop-macos-windows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User installs a trusted desktop beta and gets signed updates.

## Acceptance checks

- [ ] CI makes signed Linux and Windows installers and a notarized macOS app from a tag. Pull requests cannot read keys.
- [ ] The updater refuses an altered or older build. The User can turn off update checks.
- [ ] An update keeps vaults, device keys, pairing, and browser links.
- [ ] The vault format freezes at the first public release on any platform. Each later format change needs an explicit compatibility decision.
- [ ] The Pages manifest lists only downloads that exist.
- [ ] A security contact, release checklist, and emergency release procedure are documented.

## Scope and non-goals

The maintainer owns the signing identities. The release is a beta until ticket 69.

## Current evidence

No desktop installer is built.
