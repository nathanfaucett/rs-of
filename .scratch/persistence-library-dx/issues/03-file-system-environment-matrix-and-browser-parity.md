# 03: File System environment matrix and browser truncate/local content length

**What to build:** a developer can read one operation matrix and know which File System operations exist natively and in the browser, and why any operation is native-only. Where the browser file API permits (OPFS supports truncation), the browser binding exposes truncate and local content length through the public TypeScript wrapper, so browser applications are not artificially limited below what the environment allows. No native behavior, wire-protocol, or persisted-format changes.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [ ] A per-environment File System operation matrix is documented, with reasons for each native-only operation.
- [ ] Browser truncate and local content length are exposed where OPFS permits, or explicitly documented as unsupported with the environment reason.
- [ ] New browser tests cover the added operations through the public wrapper, including stale-revision and wrong-kind failure behavior.
- [ ] Existing File System Chromium tests (local mutations, offline reopen, sync digest behavior) still pass.
- [ ] Qualification recorded: browser coverage remains Chromium-only; the matrix extends no support claims.

## Comments

File System Chromium passed (9 tests after integration of sync interop). Browser coverage is Chromium-only.
