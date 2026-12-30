# 04: Clarify Management setup and Storage feedback

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Spec: [Shared app experience](../spec.md)

## What to build

Use the existing design system to show progress, errors, and recovery actions during Node setup and Storage administration. Keep the meaning of operator actions distinct from what the Node has verified.

## Acceptance checks

- [x] Node Create and Join show progress and an actionable next step when setup cannot continue. Preserve protected setup, trust confirmation, and Device approval behavior.
- [x] Storage shows desired Selection separately from observed Replica readiness. Saving a Selection does not grant Resource access or show the Replica as ready. A Replica the Node cannot verify remains **Unknown**.
- [x] Verify these states through the existing Unified Node composition workflow. Routine administration keeps its existing OIDC and service clients, and desktop lifecycle controls stay in the native host. No local application sync engine or backend contract change is added.

## Comments

Management passed 68 tests and the short-screen Chromium check. The two-Node transfer workflow verified Create, Join, approval, and remote Unknown readiness after Selection. The process workflow does not test the native UI.
