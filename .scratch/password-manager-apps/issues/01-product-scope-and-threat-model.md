# 01. Change the product scope and write the threat model

Status: ready-for-agent

Blocked by: None (can start immediately)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Make the stable documents state the new target, and write the threat model that later tickets use.

## Acceptance checks

- [ ] `docs/goal.md` adds a Password Manager client milestone and removes the non-goals that conflict with the spec. M1–M3 stay unchanged.
- [ ] `docs/architecture.md` describes `vault-core`, the native store, the two sync paths, and the OS autofill boundaries as target design.
- [ ] The application guidance no longer says to keep Password Manager small. The Bitwarden scope document is deleted or rewritten, and links to it work.
- [ ] README files continue to describe current support only.
- [ ] The threat model lists assets, attackers, trust boundaries, mitigations, and accepted risks. It covers a stolen locked device, a malicious peer, server, page, or app, and a compromised webview.
- [ ] The Password Manager glossary defines key epoch, personal device, and vault member.

## Scope and non-goals

Documentation only. Stable documents do not link to `.scratch`. Non-goal: a new support claim.

## Current evidence

Current goal, application guidance, and scope documents exclude native apps, mobile apps, OS autofill, TOTP, and reports.
