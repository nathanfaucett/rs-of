# 01: Explain what syncs and what needs attention

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Spec: [Shared app experience](../spec.md)

## What to build

In Password Manager and Logger, show the scope and consequence before a User links data or binds a Room. Reuse the shared sync settings and status controls. Keep navigation compact; show the affected data and recovery action in Settings without relying on hover.

## Acceptance checks

- [x] Password Manager makes explicit linking clear. Room setup names the vault and explains that an existing Storage attachment stays active. Settings identifies an affected vault without exposing protected values and explains when an edit remains local.
- [x] Logger names the active workspace and explains that a Room includes records and images and stops Storage exchange for that profile. Settings explains how to return to server sync and which part needs attention. It reports the workspace as synced only after both parts complete their current work.
- [x] The UI distinguishes pairing, Room binding, and completed exchange. A completed exchange does not claim that another Device has a current copy.
- [x] Existing Chromium workflows cover consent, Password Manager's concurrent sync paths, and Logger's Room restart, delayed image delivery, and account isolation. Existing data mappings and sign-out behavior stay unchanged.

## Comments

Chromium verified locked-vault Room consent, explicit linking, and concurrent Storage and Room exchange. Logger verified delayed image sync, Storage stopped across Room restart, and two-account isolation. The clean profile checks both record and image completion before reload.
