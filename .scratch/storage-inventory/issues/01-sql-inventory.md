# 01: View SQL database inventory

Status: ready-for-agent

**What to build:** On a new Installation, an administrator can open **Storage** from either an Application or a User in Management, select the other, and browse the live SQL databases that Storage knows about for that pair.

**Blocked by:** None (can start immediately)

- [ ] Provide one bounded, paginated Storage catalog endpoint. Require both canonical selectors, use stable ordering, and return Resource ID, optional name, and confirmed type. Keep the existing namespace-scoped content contract unchanged.
- [ ] Storage authenticates the Management caller and checks the explicit Installation-scoped `storage.catalog.read` grant. New installations add the grant to the `admin` role on `of:management`, not the IdP Application. The target pair does not identify the caller.
- [ ] Both entry points use the same view and generated Storage client. Distinguish loading, empty SQL results, access denied, and service unavailable. Do not show stale results after a pair change or report unsupported types as empty.
- [ ] Real-backend browser and Storage owner tests verify both entry points, two Users and two Applications, pagination, and unnamed Resources. Missing or wrong-audience credentials and missing or revoked grants do not disclose metadata. Inventory access alone cannot read or modify another User's Resource content.
- [ ] Verify that the list omits deleted and initializing databases and does not create or open Resource copies. Regenerate and check OpenAPI and the clients.

**Scope and limits:** SQL only. Storage inventory is metadata only and does not discover copies known only to offline Devices. The current SQL list is namespace-scoped; the administrative contract is not yet implemented. See the [spec](../spec.md).
