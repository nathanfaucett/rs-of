# 01: View SQL database inventory

Status: ready-for-agent
Work status: resolved

**What to build:** On a new Installation, an administrator can open the first-level **Storage** page in Management, select a User and Application, and browse the live SQL databases that Storage knows about for that pair.

**Blocked by:** None (can start immediately)

- [x] Provide one bounded, paginated Storage catalog endpoint. Require both canonical selectors, use stable ordering, and return Resource ID, optional name, and confirmed type. Keep the existing namespace-scoped content contract unchanged.
- [x] Storage authenticates the Management caller and checks the explicit Installation-scoped `storage.catalog.read` grant. New installations add the grant to the `admin` role on `of:management`, not the IdP Application. The target pair does not identify the caller.
- [x] The Storage navigation entry opens a dedicated page that uses the generated Storage client. Distinguish loading, unauthenticated, empty SQL results, access denied, and service unavailable. Do not show stale results after a pair change or report unsupported types as empty.
- [x] Real-backend browser and Storage owner tests verify both entry points, two Users and two Applications, pagination, and unnamed Resources. Missing or wrong-audience credentials and missing or revoked grants do not disclose metadata. Inventory access alone cannot read or modify another User's Resource content.
- [x] Verify that the list omits deleted and initializing databases and does not create or open Resource copies. Regenerate and check OpenAPI and the clients.

**Scope and limits:** This ticket establishes the shared, metadata-only inventory contract. It does not discover copies known only to offline Devices. Filesystem and KV details are completed by the dependent tickets. See the [spec](../spec.md).
