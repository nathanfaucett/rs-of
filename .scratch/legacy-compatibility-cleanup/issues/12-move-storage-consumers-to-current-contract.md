# 12: Move Storage consumers to the current generated contract

**What to build:** Every Storage caller uses the current generated model owner and Rust Storage API client. The old surface remains temporarily available so this wide refactor stays green before contraction.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] All model consumers use the single current Storage model owner.
- [x] All Rust API callers use the single current Storage API client.
- [x] No new adapter, rename shim, or parallel wrapper is introduced.
- [x] Current Storage behavior is unchanged and affected owner tests pass.
- [x] A consumer search proves that no caller requires the old generated surface.

## Comments

Resolved. Consumers use only http::storage_api and of_storage_api_client. Canonical contracts, Storage 37, and Storage TypeScript 38 tests passed. Four SQL owner failures remain unresolved and are not claimed unrelated.
