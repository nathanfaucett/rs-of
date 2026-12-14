# 01: KV consumed transaction returns typed error

**What to build:** an application that uses a KV browser transaction after `commit()` or `rollback()` gets a typed, catchable error instead of a Rust panic inside the WASM module. Behavior matches the SQL WASM transaction, which consumes its handle, and the binding no longer uses panic-style unwraps on the consumed transaction path. No engine, wire-protocol, or persisted-format changes.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [ ] Every operation on a consumed KV WASM transaction returns a typed error; no `unwrap()` remains on that path.
- [ ] The KV TypeScript wrapper surfaces the failure as its standard typed error, not a WASM panic.
- [ ] New KV Playwright browser tests cover use after commit and use after rollback through the public `Transaction` class on real IndexedDB.
- [ ] Existing KV browser tests, including the offline tarball packaging test, still pass.
- [ ] Qualification recorded: Chromium-only browser coverage; no support-matrix change.

## Comments

KV Chromium passed after the review fixes (40 tests), including packed consumers. Browser coverage is Chromium-only.
