# 04: File System wrapper adopts generated WASM declarations

**What to build:** the File System TypeScript wrapper imports the generated WASM declarations instead of maintaining a hand-written duplicate interface, matching the SQL and KV wrappers. Interface drift between the Rust binding and the wrapper now fails type checking instead of reaching runtime. Public wrapper behavior is unchanged apart from type-level corrections the generated declarations reveal.

**Blocked by:** 03 (File System environment matrix and browser truncate/local content length)

**Status:** ready-for-agent

Work status: resolved

- [ ] The hand-written WASM module/handle interfaces are deleted; the wrapper imports generated declarations.
- [ ] Any signature mismatches revealed by the generated types are resolved at the binding or wrapper, with public behavior documented.
- [ ] File System package type check, lint, and Chromium browser tests pass.

## Comments

Generated types were checked by the File System build and type check; the Chromium suite passed.
