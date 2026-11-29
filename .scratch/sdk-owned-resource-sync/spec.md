# SDK-owned Resource sync and recovery

Status: ready-for-agent
Work status: resolved

Advances [M2 and M3 of the product goal](../../docs/goal.md#milestones). Applies the same ownership rules to future M4 adapters without adding browser KV or filesystem replication.

## Problem Statement

Password Manager asks the User for a Storage Resource ID to recover older data. A User normally has no record of that internal ID. Password Manager also repeats work that other Applications would need: it finds and registers Resources, stores bindings, opens sync sessions, and tracks publication receipts.

## Solution

Users create and use vaults offline. After sign-in, they can connect local data to Storage, resume sync, restore synced data on a fresh browser, or review a merge of current-format histories. No normal workflow needs a Resource ID. The sync SDK manages Resource discovery, binding, transfer, and publication outcomes. Password Manager owns vault content, encryption, validation, and consent. Replace obsolete paths rather than supporting old formats alongside the new flow.

## User Stories

1. As a User without an account, I want to create, unlock, and edit a vault offline, so that Storage is not required for local use.
2. As a User signing in, I want sign-in alone to create no Resource and send no history, so that I control the destination and transfer.
3. As a User enabling sync, I want to review the Installation, account, and destination in readable terms, so that I can approve the transfer without a Resource ID.
4. As a User retrying first upload, I want the same destination used, so that a retry does not create a duplicate.
5. As a User who loses a publish reply, I want an honest status, so that I do not mistake unknown publication for success.
6. As a User with an established binding, I want reconnect and retry to use it, so that I do not select a Resource again.
7. As a User on a fresh browser, I want to find and restore my synced data without an ID, so that I can unlock it with my vault password.
8. As a User with independent local and remote history, I want to approve or decline the merge before the app sends local history, so that I can keep both copies unchanged.
9. As a User with a pending merge, I want to check or resolve the exact operation, so that a reload cannot cause unsafe replay.
10. As a User who signs out, changes accounts, or detaches, I want sync to stop and local data to remain, so that another session cannot use my binding.
11. As a User denied access or Selection, I want a clear next step, so that I can get authorized without the app bypassing policy.
12. As an Application developer, I want to supply my local handle and stable logical key, so that I do not implement a binding store, transport, or receipt workflow.
13. As an operator, I want exact Resource IDs to remain available in administrative tools, so that I can investigate or configure Selection.
14. As an Application developer, I want unsupported sync to fail explicitly, so that I do not mistake a placeholder for a completed exchange.

## Implementation Decisions

### Ownership

- Applications create and manage local data through `@ofsdk/sql`, `@ofsdk/kv`, or `@ofsdk/file-system`. These facades own persistence and reconciliation. They do not know Storage URLs, OIDC sessions, Resource Namespaces, or Device policy. A local name or path is not a Storage Resource ID.
- Storage owns the remote Resource Catalog, identity, access, and server-side sync adapters. Device owns approval and Device configuration operations used for Selection. Management supplies administrative permissions. Catalog presence, a User token, and Device approval are not substitutes for Selection or current Resource access. Keep the existing owner checks.
- `@ofsdk/sync-sdk` owns client orchestration over a caller-owned local handle: lookup, explicit registration, binding, guarded transfer, publication recovery, cancellation, and active sync scheduling. Reuse the Storage client and SQL sync lifecycle. The raw sync client owns framing and socket I/O; the SQL facade owns exchange, staging, and atomic local publication. Add no duplicate data CRUD interface or protocol.
- Take a captured verified sign-in context and a narrow guarded Storage capability. Reuse OIDC verification and Storage token exchange. Add no second authentication flow, persistence of credentials, or token cache. Preserve verified service bases and prefixes. Scope the binding to the Installation, verified Storage destination, User subject, and Application. Use the actual OAuth Client for token exchange, not as part of the Resource Namespace.
- Password Manager owns encryption, the current vault schema, history record policy, vault validation, master-password checks, current encrypted backup features, and consent UI. The SDK can call Application policy on private SQL stages; it must not import vault code or receive passwords or decrypted records.

### Discovery and sync

- The Application supplies one stable logical creation key and a display label. Use the verified binding for an established replica, or use read-only lookup by exact key. Use the identity returned by Storage. Never derive an ID, select a Resource by name, search older keys, or ask the User for an ID. Discovery, sign-in, and review do not create a Resource or activate sync. Report denied, fenced, and unavailable operations as errors, not as absence. A Tombstone does not permit implicit replacement.
- First upload explicitly ensures the keyed destination only after consent. Preserve the existing first-upload guard when other SQL Resources make the destination uncertain; do not add a way to enroll those Resources. Use guarded upload and require the exact publish reply. History alone does not confirm upload. If Storage confirmed publication but the local binding save failed, retry only the local save under the original verified session. Never fall back to unguarded exchange.
- Restore only from the current keyed Resource via read-only Pull. Publish history and the binding atomically into a local database with no retained SQL history. Recheck eligibility at publication. A provisioned schema or deleted data counts as history. An unavailable standalone cold copy is not a reason to use write-capable sync or create a Resource.
- For independent current-format histories, use a pinned read-only snapshot and a private SQL candidate. Validate the source and candidate against Application policy. Require consent for the exact context, source, and reviewed revisions before sending the candidate. A change invalidates approval. Preserve compatible history, encryption envelopes, and Tombstones. Use compare-publish with the exact operation and candidate revisions. Publish locally only after verified Storage publication, with the local revision check and binding in the same commit.
- Resume a pending merge only for the original verified sign-in. An authorized fresh sign-in to the same context may resolve the exact outstanding operation but cannot replay it. A missing receipt does not mean cancellation; only the result of the owner resolution operation can confirm cancellation or publication. Do not start a new merge while an earlier one remains unresolved.
- Require explicit activation for established sync in the current runtime. Use the verified binding for the initial exchange and, while active, use commits from the same runtime, reconnect, or explicit retry to trigger exchange. Serialize activity on the same replica. Detach, sign-out, or a context change stops new work and fences stale results. An already committed operation can survive cancellation. Keep the database usable and caller-owned after sync closes.

### Replacement and support

- Support only the new sync binding and pending-operation formats. Use one format for each, with no record version, conversion, compatibility reader, or fallback. Do not read or migrate metadata from the replaced paths. Invalid active metadata blocks sync rather than triggering a new binding. Fresh setup uses supported data and the new paths. Do not automatically erase local or remote data, rekey an existing Resource, or claim older data can be restored.
- Replace or create the current paths and delete superseded code, fixtures, and guidance. Remove older keyed and unkeyed Resource recovery, retained replica lookup and retirement, and old vault upgrade paths in Password Manager. Keep current encrypted backup import/export. Retain low-level owner operations used for real transfers or administration; delete superseded wrappers rather than preserving them for compatibility.
- Reuse existing Storage OpenAPI operations, SQL history exchange, and Storage framing. This change adds no wire version and requires no server data migration. Keep Resource IDs internal to sync or available through administrative contracts.
- Qualify browser SQL first. Local KV and filesystem operations, existing native replication, and real remote filesystem operations remain unchanged. Remove fake KV Resource creation and no-op sync success. Unsupported sync fails explicitly. Do not build a common adapter interface without a second real adapter.
- Update current docs with the new workflow. Clarify in target architecture that the sync adapter supplies transport and remote reconciliation at the persistence facade seam; each product Application does not implement them.

## Testing Decisions

- Test through the public browser sync SDK with real SQL/WASM persistence and controlled Catalog and socket responses, as in the SQL lifecycle tests. Cover no network at construction, exact key and context, no name matching, safe receipt outcomes, reload of new-format metadata, invalid active metadata, concurrent requests, authorization failure, and cancellation races. Keep tests at the public seam; do not duplicate wire fixtures.
- Use real-backend Chromium Password Manager tests for offline CRUD, guarded first upload, established sync, read-only restore, and merge approval and decline. Use IDs only in fixtures, owner assertions, or administration. Check that unsupported or unrelated history is not silently opened or replaced. Assert that the app has no raw ID entry or required ID confirmation. Inspect Storage for ciphertext and absence of plaintext secrets and master passwords.
- Reuse fault injection for lost receipts, interrupted current-format merges, changed revisions, failed local saves, and sign-out. Check persisted outcomes at both owners. Verify that a failure cannot trigger unguarded transfer or a second binding. Test explicit unsupported KV/filesystem sync without changing working local or remote filesystem operations.
- Run filtered builds, tests, lint, and type checks for affected packages and dependents. Run the real-backend browser cases; unit tests alone do not qualify sync. Run owner and generated-client checks if public contracts change. Record results and qualification limits in CI.

## Out of Scope

- Backward compatibility, legacy recovery or upgrade, data migrations, versioned sync metadata, and automatic deletion of old persisted data.
- Browser KV or filesystem replication, new native transports, and npm publication.
- Shared Installation Device migration, two-Device qualification, cross-browser support, durable replay, and continuous remote delivery.
- Changes to OIDC, Device approval, Selection policy, Storage authorization, or direct administrative workflows.

## Further Notes

Current source includes guarded browser SQL transport and single-Node Chromium evidence. Resource discovery, binding, and some publication orchestration still live in Password Manager. This spec defines the target; it does not qualify new behavior.
