# 19. Unlock the extension through the desktop app

Status: ready-for-agent

Blocked by: [06](06-device-unlock-and-session-protection.md), [18](18-extension-browsers.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User unlock the desktop app once and then use the browser extension without another password.

## Acceptance checks

- [ ] A small native messaging host connects the extension to the running desktop app on the three desktop systems.
- [ ] The first connection needs approval in the desktop app with a matching code on both sides. The desktop can list and remove linked browsers.
- [ ] The two sides use an authenticated, encrypted session with replay protection. Another local process that starts the host gets no vault data.
- [ ] The desktop app is the only vault owner while linked. The extension requests matches and single items and stores no second copy.
- [ ] A lock on the desktop locks linked browsers at once.
- [ ] If the desktop app is closed, the extension offers its own vault or tells the User to start the app. The choice is clear and stored.
- [ ] Installation and removal of the desktop app add and remove the host manifest for Chrome, Edge, and Firefox.
- [ ] Tests use a real browser and a real desktop build.

## Scope and non-goals

Owns the host, the link protocol, and its UI. Safari uses its app bridge from ticket 18.

## Current evidence

Native messaging starts a separate host process, uses stdin and stdout, and limits a message to the browser to 1 MB. The host must therefore connect to the running app and page its results.
