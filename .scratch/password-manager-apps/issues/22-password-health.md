# 22. Report weak, reused, and exposed passwords

Status: ready-for-agent

Blocked by: [03](03-web-and-extension-cutover.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a User find the passwords that they must change first.

## Acceptance checks

- [ ] The report lists weak, reused, and old passwords, sites that use HTTP, and logins without TOTP where the User asks for that check.
- [ ] All checks except breach lookup run locally and offline.
- [ ] Breach lookup is off by default. It sends only a five-character hash prefix through a range API, requests padded responses, and explains this before the first use.
- [ ] The report opens the item and its website. A corrected item leaves the report at once.
- [ ] The report never writes results to disk or sync in plaintext.
- [ ] The report for 5,000 items does not block the UI.
- [ ] It works on web, extension tab, desktop, and mobile.

## Scope and non-goals

Owns local analysis and one optional lookup. Use an existing strength library. Non-goals: background monitoring and a report service.

## Current evidence

No report exists now.
