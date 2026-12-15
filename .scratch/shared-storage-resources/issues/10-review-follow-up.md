# 10: Shared Storage Resource review fixes

Status: ready-for-agent
Work status: resolved

**Outcome:** Reject legacy filesystem data at startup when the owner index is empty and the catalog is populated. Allow read-only downloads and reserve local Residency changes for the owner. Read member grants after the liveness lookup. Document that the app must keep one persistent local SQL database per Resource.

**Acceptance:** Cover catalog startup and the Storage router and WebSocket checks. Do not add migration, fallback, persisted SDK binding, protocol changes, or broad operation fences. Leave unrelated Management fixtures unchanged.

## Closeout

Review: 59 focused tests passed, with OpenAPI/client generation and strict Clippy using `--no-deps`. Tests cover standalone/shared filesystem startup rejection, socket mode checks, and Residency authorization. The review did not add migrations, fallback, persisted SDK binding, protocol changes, or broad fences. Strict Clippy with dependencies reports warnings in generated code.
