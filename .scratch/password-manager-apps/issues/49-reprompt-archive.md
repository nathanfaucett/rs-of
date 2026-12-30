# 49. Reprompt and archive

Status: ready-for-agent

Blocked by: [04](04-item-rows.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User protects a sensitive item with a second prompt and archives an item that is no longer used.

## Acceptance checks

- [ ] A protected item asks for the master password or device unlock before it shows, copies, edits, fills, or exports a secret.
- [ ] Archived items leave the default list and autofill. An archive view restores them.
- [ ] Bitwarden JSON import and export keep both states.
- [ ] The lock deadline and reprompt are separate.

## Scope and non-goals

The UI states that reprompt protects against another person at an unlocked device, not against a compromised app.

## Current evidence

The Bitwarden importer rejects both states.
