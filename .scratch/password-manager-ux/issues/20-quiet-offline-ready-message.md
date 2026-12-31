# 20: Show the offline-ready message once

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User sees "Ready for offline use" when the app first becomes ready, not on every load.

## Acceptance checks

- [ ] The message appears once for a browser profile.
- [ ] Update, missing asset, and setup failure messages still appear each time they apply.
- [ ] Notifications do not cover the main action or search field at desktop or phone width.
- [ ] Logger still shows correct offline messages.

## Scope and evidence

The message appeared on every load and covered the search field.

## Comments
