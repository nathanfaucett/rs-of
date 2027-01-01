# 16: Split Settings into sections

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Settings has Sync and devices, Security, and Sharing. Each section has its own address.

## Acceptance checks

- [ ] Each section opens directly, supports Back, and works offline.
- [ ] Existing device invite links still work.
- [ ] Security has the lock timeout and master password.
- [ ] Lock vault is a normal action and is not red.
- [ ] Sharing appears only where the current app supports it, or explains what to do first.
- [ ] Import and export stay under Tools.

## Scope and evidence

Only place the device settings; do not change their workflow. The device-groups work owns them.

## Comments
