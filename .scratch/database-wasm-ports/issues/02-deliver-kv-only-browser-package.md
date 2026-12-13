# 02: Deliver the KV-only browser package

**What to build:** `@ofsdk/kv` builds and loads a KV-owned WASM port instead of the combined database port. Application developers get the existing KV TypeScript behavior through a generated interface that contains no SQL types, and maintainers can build and qualify KV without producing a SQL artifact.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

## Scope and non-goals

Create the KV-owned browser adapter, move the KV bindings and qualification to that owner, and rewire the KV package and its build inputs. Preserve plain JSON-serializable TypeScript values and the existing package-private release status. Leave the combined port available for SQL until ticket 03. Do not add signed-in Storage KV synchronization, application adoption, a global WASM runtime, SQL tagged values, or package publication.

## Dependencies

No ticket gates this work. Ticket 01 may proceed in parallel because it changes the shared tagged codec used by SQL, not KV's plain JSON value interface. If the tickets are integrated concurrently, preserve the codec move and keep the temporary combined SQL port buildable.

## Acceptance checks

- [ ] A KV-owned WASM crate exports KV database, client, transaction, history transport and role, committed-change event, and subscription types, with no SQL exports.
- [ ] `@ofsdk/kv` builds and initializes only the KV-generated module and does not require a SQL-generated artifact.
- [ ] Existing KV TypeScript CRUD, scans, expiry, explicit transactions, cloning, deadlines, errors, and plain JSON values retain their public behavior.
- [ ] Real Chromium tests prove persistent reopen, offline history convergence for writes and deletions, fresh-transport retry, cancellation, oversized-frame rejection, and committed-change observation.
- [ ] Raw KV coverage currently exercised through the SQL artifact is owned by the KV suite, including rejection of stale writes and distinct committed event payloads.
- [ ] KV history exchange still uses caller-owned ordered frames and canonical KV history sessions; no second sync implementation or automatic scheduler is introduced.
- [ ] KV package root and browser entry points, generated declarations, and WASM asset load in both tested package forms.
- [ ] Build scripts, locked dependency inputs, task dependencies, and KV documentation name the KV-owned port and allow an independent locked build.
- [ ] The temporary combined SQL port and supported SQL behavior remain buildable; the combined crate is not deleted in this ticket.
- [ ] Focused KV browser tests, TypeScript build/check/lint, relevant Rust checks, and affected SQL build checks pass.

## Current evidence and qualification limits

KV currently has a private TypeScript wrapper and no production application or SDK consumer was found in the review. Its browser suite covers real IndexedDB and `MessageChannel` history exchange, while some raw commit behavior is qualified through the SQL artifact. No baseline artifact size or performance was measured. This ticket qualifies the KV-owned package only; final combined-port removal and affected-application qualification belong to ticket 03.
