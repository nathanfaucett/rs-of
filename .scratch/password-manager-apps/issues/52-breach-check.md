# 52. Check for exposed passwords

Status: ready-for-agent

Blocked by: [51](51-password-health.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User can check if a password appears in known breaches without disclosure of the password.

## Acceptance checks

- [ ] The check is off by default and explains what leaves the device.
- [ ] It sends only a five-character hash prefix through a range API and requests padded responses.
- [ ] The request has no User, item, or site data.
- [ ] Offline and service errors do not mark a password as safe.
- [ ] Results appear in the report and are not stored.

## Scope and non-goals

Non-goal: background monitoring.

## Current evidence

No breach lookup exists.
