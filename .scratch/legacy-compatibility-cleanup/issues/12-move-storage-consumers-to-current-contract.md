# 12: Move Storage consumers to the current generated contract

**What to build:** Every Storage caller uses the current generated model owner and Rust Storage API client. The old surface remains temporarily available so this wide refactor stays green before contraction.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] All model consumers use the single current Storage model owner.
- [ ] All Rust API callers use the single current Storage API client.
- [ ] No new adapter, rename shim, or parallel wrapper is introduced.
- [ ] Current Storage behavior is unchanged and affected owner tests pass.
- [ ] A consumer search proves that no caller requires the old generated surface.
