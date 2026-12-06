# 06: Establish Installation-level Device lifecycle

**What to build:** An Installation administrator manages Devices as approved Installation endpoints rather than User-owned data principals. Device enrollment, pairing approval, rename, restriction, and revocation work through Device and generated clients without an owner subject. Delete Device transfer, old-owner cleanup, Device-owned Selection, related schemas, APIs, UI, and tests. Management continues to authorize administration. After this ticket, native Resource Selection is intentionally absent until Storage-owned Selection arrives; this is an integration-stage limit, not a release claim.

**Blocked by:** 02 — Complete owner contracts and fresh administrator policy.

**Status:** ready-for-agent

- [ ] Device records and observations contain Installation endpoint identity, approval state, configuration, and lifecycle metadata, with no User owner.
- [ ] Authorized Users can enroll and approve Devices through the current endpoint-key proof contract without establishing Resource access.
- [ ] Rename, restriction, listing, and revocation work through Device APIs and the management application.
- [ ] Device transfer requests, transfer Permissions, old-owner cleanup, pending cleanup, owner activation, and singular owner lookup are absent.
- [ ] Device-owned Selection records, routes, generated contracts, repository behavior, and UI are absent rather than merely denied.
- [ ] Management Permissions remain necessary for Device administration and do not become Resource grants.
- [ ] Fresh Installation setup and Device lifecycle acceptance pass through public contracts; unsupported retained Device state is refused intact.
- [ ] Documentation states that native Resource Selection is pending later tickets and makes no shared-Replica qualification claim yet.
