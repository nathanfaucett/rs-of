# 10: KV and File System quickstart examples

**What to build:** a first-time Rust consumer can open a KV store and a File System and perform basic operations by copying a minimal example, matching the existing SQL example style. Examples use the final unified conventions (handles, sync interop, value type names) and compile and run as crate examples in CI.

**Blocked by:** 05 (Unified handle conventions), 06 (Unified sync interop), 07 (Disambiguate SQL and KV value type names)

**Status:** ready-for-agent

Work status: resolved

- [ ] A minimal KV example covers open, get/set, scan, and an explicit transaction, matching the SQL example style.
- [ ] A minimal File System example covers open, directory/file creation, write/read, and close.
- [ ] Both examples compile and run under the curated feature sets; Clippy passes.
- [ ] Examples reference the unified public API only; no engine-internal or deprecated names are used.

## Comments

Both examples ran successfully and focused example Clippy passed. The full curated test suite was not verified.
