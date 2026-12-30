# 46. Link Chrome to the desktop app

Status: ready-for-agent

Blocked by: [13](13-desktop-session-protection.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User unlocks the desktop app once and fills in Chrome.

## Acceptance checks

- [ ] A small native messaging host connects Chrome to the running app.
- [ ] The first link needs approval in the desktop app with the same code on both sides. The app lists and removes linked browsers.
- [ ] The link is authenticated and encrypted, with replay protection. Another local process gets no vault data.
- [ ] The linked extension requests matches and single items and keeps no second copy.
- [ ] A desktop lock locks the browser at once.
- [ ] When the app is closed, the User can start it or use the extension's own vault.
- [ ] Tests use a real Chrome and a real desktop build on Linux.

## Scope and non-goals

Start with Linux and Chrome. Ticket 47 adds other systems.

## Current evidence

Native messaging starts a separate process and limits a message to the browser to 1 MB.
