# 08: Independent-process coverage with a second User actor

Status: ready-for-agent
Work status: resolved

**What to build:** the existing independent-process system scenarios drive a second User actor end to end against the real service processes: the owner grants access, the member reads, the member writes when the grant is read-write, the read-only member is denied writes, and the revoked member is denied on the next session. The scenarios use the generated clients, not private internals, and keep the existing serial execution and isolated temporary state rules. This ticket adds coverage only; it introduces no new production behavior.

**Blocked by:** 02 (Grant routes and Storage client methods), 04 (Sync WebSocket member sessions)

- [x] The system scenarios create real service processes with isolated temporary state, as today.
- [x] A second User actor reads the owner's SQL Resource through the generated client after a grant.
- [x] The second User actor writes when the grant is read-write and is denied when the grant is read-only.
- [x] The revoked member is denied on the next session.
- [x] Scenarios run serially with the existing bounded waits, and no scenario uses private internals.
- [x] Recorded qualification limits: local composition only; no WAN, no browser, and no claim of shared-Device convergence.

## Closeout

The new shared SQL and private-root independent-process tests passed. Five existing scenarios returned Management HTTP 403 before reaching Storage. Source shows unchanged token fixtures; no baseline binary was run to establish that the failures predate this change. Local only; no browser, WAN, or shared-Device convergence qualification.
