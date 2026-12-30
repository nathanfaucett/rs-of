# 05: Share offline readiness and recovery

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Shared app experience](../spec.md)

## What to build

Use one readiness check and feedback pattern for Password Manager and Logger. Users can tell whether offline use is ready, an update is waiting, or they need to retry without clearing site data.

## Acceptance checks

- [ ] Both web apps reuse the existing offline helper and common asset-check and notice handling. Preserve app-specific instructions that protect local data and the Password Manager extension exemption.
- [ ] Keep existing cache keys, update rules, and each app's navigation fallback. Extract service-worker mechanics only where behavior is the same.
- [ ] Browser tests cover first use, offline reload on supported routes, and setup failure. A readiness or update problem does not clear local application data or misreport network reconnection.
