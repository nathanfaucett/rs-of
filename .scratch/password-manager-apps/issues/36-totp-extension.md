# 36. Scan and fill TOTP codes in the extension

Status: ready-for-agent

Blocked by: [35](35-totp-view.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User scans a site's QR code and later fills the code in the browser.

## Acceptance checks

- [ ] The extension scans the visible tab only after a User action. Web and desktop accept an image or camera.
- [ ] The extension fills a detected one-time-code field on a matched site.
- [ ] An option copies the code after a password fill. It is off by default.
- [ ] Fill follows the origin checks for passwords.

## Scope and non-goals

Non-goal: automatic fill or submit.

## Current evidence

The extension has no code support.
