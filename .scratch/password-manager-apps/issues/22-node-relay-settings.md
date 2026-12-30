# 22. Get relay settings from a Node

Status: ready-for-agent

Blocked by: [21](21-connect-across-networks.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

A User with a Unified Node gets working relay settings without typing them.

## Acceptance checks

- [ ] The Node publishes STUN and TURN settings with short-lived credentials.
- [ ] Clients renew credentials before expiry and keep manual settings as an override.
- [ ] The OpenAPI contract and generated clients are updated.
- [ ] The Node documentation shows a tested TURN server setup.
- [ ] Unauthorized callers cannot get TURN credentials.

## Scope and non-goals

Non-goal: a relay service operated by the project.

## Current evidence

The Node publishes a signaling endpoint only.
