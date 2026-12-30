# 01. Change the product scope and write the threat model

Status: ready-for-agent

Blocked by: None (can start immediately)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Make the stable documents state the new target, so that later tickets do not conflict with repository guidance. Write the threat model that later tickets use.

## Acceptance checks

- [ ] `docs/goal.md` adds a product milestone for Password Manager clients and removes the non-goals that conflict with this spec. M1–M3 stay unchanged.
- [ ] `docs/architecture.md` describes the native client: `vault-core`, the native store, the two sync paths, and the OS autofill boundaries. It marks them as target design.
- [ ] `apps/AGENTS.md` no longer tells contributors to keep Password Manager small.
- [ ] `apps/password-manager/bitwarden-scope.md` is deleted or rewritten to match this spec. It keeps no contradictory bounds, and its inbound links work.
- [ ] `README.md` files continue to describe current support only.
- [ ] A threat model in `apps/password-manager/docs/` lists assets, attackers, trust boundaries, mitigations, and accepted risks for each attacker in the spec.
- [ ] `apps/password-manager/GLOSSARY.md` defines the new terms: key epoch, personal device, and vault member.

## Scope and non-goals

Documentation only. Stable documents must not link to `.scratch`. Non-goal: a support claim for any new platform.

## Current evidence

The current goal, app guidance, and scope documents exclude native apps, mobile apps, OS autofill, TOTP, and reports.
