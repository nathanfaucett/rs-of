# Storage inventory in Management

Status: ready-for-agent
Work status: complete

## Problem Statement

An Installation administrator cannot see which SQL databases, KV stores, and filesystems Storage has registered for another User in an Application. The existing Storage lists are limited to the verified caller's User/Application namespace. The administrator needs an inventory, not access to the contents.

## Solution

Add a dedicated, first-level **Storage** page to the Management Application. Select a User and Application to show the live Resources that the selected Storage service knows about for that pair. Storage owns the catalog and checks the caller's explicit Management grant before returning metadata.

## User Stories

1. As an Installation administrator, I want Storage as a first-level Management page, so that I can find it alongside Applications, Devices, and Users.
2. As an Installation administrator, I want to select a User and Application on Storage, so that I can inspect the Resources in that exact namespace.
3. As an Installation administrator, I want one inventory for a User and Application across its OAuth Clients, so that I do not count the same Resource more than once.
4. As an Installation administrator, I want to see each Resource's name, stable ID, and type, so that I can distinguish SQL databases, KV stores, and filesystems, even when names repeat or are absent.
5. As an Installation administrator, I want a database that supports both SQL and KV to appear once with both capabilities, so that I do not mistake it for two Resources.
6. As an Installation administrator, I want a paginated list, so that I can browse a large namespace without requesting all entries at once.
7. As an Installation administrator, I want to distinguish no registered Resources from access denied, service failure, and unavailable KV inventory, so that I do not mistake missing information for an empty namespace.
8. As an Installation administrator, I want the same inventory capability after an authorized upgrade, so that I do not have to reinstall or recreate data.
9. As a User, I want other callers to need an explicit grant to inspect my Resource metadata, so that knowing my ID or Application ID does not reveal it.
10. As a User, I want an inventory grant to leave my Resource contents protected, so that administration does not bypass namespace access or encryption.
11. As a User, I want opening an empty namespace to create nothing, so that a Management read cannot provision Storage for me.

## Implementation Decisions

- Add one paginated, read-only Storage catalog endpoint for an exact `(User subject, Application)` pair. Require both selectors. Use canonical identities from the current Installation, not an OAuth Client ID, Device ID, or URL. Return stable Resource IDs, optional display names, and confirmed types or capabilities. Use deterministic page ordering and bound the page size.
- Authenticate the caller with a Management Application session and a token valid for the Storage inventory operation. Storage checks the explicit Installation-scoped `storage.catalog.read` grant through Management before returning results. Request filters are not caller identity. Deny by default; ordinary Storage read grants, another Application's roles, and the `admin` role name alone do not authorize inventory.
- Put the permission on the `admin` role of the Management Application (`of:management`) for new installations. For existing installations, provide an explicit, idempotent upgrade for the retained Management policy. Preserve custom grants and assignments. Do not recreate a removed role or assignment, restore a revoked grant on retry, or grant this permission to a legacy IdP policy.
- Reuse Storage's authoritative catalogs and live-entry rules. Do not show deleted or initializing entries. The inventory path must not open or create Resource copies, register a namespace, or start replication. In particular, the filesystem inventory read must not use a path that creates a missing catalog or writes to the namespace registry.
- Model capabilities from catalog evidence. When SQL and KV share a Resource ID, list that identity once and mark only the capabilities Storage can confirm. If standalone KV Resources have their own identity, record them through a Storage-owned registration path and include them in the inventory. Do not infer KV capability from file names, open replicas, or the existence of a SQL record. Do not treat unsupported KV discovery as a successful empty KV list.
- Add Storage to the Management first-level navigation and dashboard. The page selects both a User and Application and shows one exact pair at a time. Use the selected Storage service URL and generated Storage client. An unnamed Resource remains visible by ID. Show loading, unauthenticated, denied, empty, and unavailable states separately. Do not display results from the previous pair after a selection change.
- Keep existing Storage content routes, token semantics, encryption, and Resource IDs unchanged. Make the inventory contract additive. Any new KV metadata must preserve existing identities and content; use an explicit migration or report unavailable capability when an older record cannot establish it. Regenerate the contract and clients from the owner definitions.

## Testing Decisions

- **Primary seam: real-backend Management browser flow.** Verify the first-level Storage navigation and dashboard link. Use two Users and two Applications with overlapping display names. Register SQL, independently cataloged KV where supported by the chosen Storage model, and filesystem Resources through owner interfaces. Verify pair selection, pair isolation, type labels, and distinct empty, unauthenticated, denied, and unavailable states. Reuse the established Management Playwright and backend lifecycle fixtures; do not add production seed paths.
- **Owner seam: Storage's public HTTP contract with real Management policy and Storage catalogs.** Verify an authorized caller can list the requested pair, pagination does not repeat or omit entries in a fixed catalog, shared SQL/KV identity appears once, and unavailable KV is not reported as empty. Check unnamed, deleted, and initializing Resources. Verify absent or wrong-audience credentials and a missing or revoked grant do not disclose metadata. Verify an inventory-only grant cannot open or mutate another User's Resource content through existing routes.
- Verify that listing an empty namespace creates no catalog or Resource. Test fresh and retained policy through existing setup or upgrade interfaces, including idempotent retry and preservation of deleted roles, revoked grants, and unrelated assignments. Assert observable behavior, not SQL layout, internal calls, or component state.
- Run the focused owner and browser tests, affected TypeScript checks, and OpenAPI/generated-client checks before qualification.

## Out of Scope

- Browsing SQL tables or rows, KV keys or values, or filesystem paths or contents; querying, exporting, or decrypting data.
- Creating, changing, or deleting Resources from Management; changing Device Selections or Residency; discovering copies known only to offline Devices.
- Installation-wide scans across all User/Application pairs, new general-purpose KV data operations, and changes to IdP credentials or role ownership.

## Further Notes

- This advances [M3: User/resource administration](../../docs/goal.md#m3--two-device-offline-use-and-administration), with the KV catalog work limited to inventory. It does not depend on broader Storage administration.
- Dependencies: the Management Application identity and policy, the existing IdP User and Application selectors, and authoritative Storage catalog reads. KV metadata support is a delivery requirement, not a claim about the current public contract.
- Current evidence: Storage catalogs SQL databases and filesystems by Resource Namespace. Native KV shares the database Resource ID; the inventory records KV evidence on that catalog entry and reports unknown for legacy rows. The Management Application exposes an explicit policy upgrade for retained Installations. The Management browser flow and focused owner tests cover the inventory and upgrade behavior.
