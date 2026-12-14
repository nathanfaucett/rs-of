# 09: SQL facade doc grouping and feature capability tables

**What to build:** a Rust consumer can navigate the SQL facade without reading source: its API documentation groups operations into queries, hosting, sync sessions, and publication. SQL and KV each gain a per-feature capability table stating what every feature enables and how the sync, browser, staging, and validation features relate, so feature selection no longer requires reading build configuration. Documentation only; no feature renames and no behavior changes.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [ ] SQL facade rustdoc groups all public operations into queries, hosting, sync sessions, and publication; history/restore/publication operations are discoverable by purpose.
- [ ] SQL and KV feature tables cover every feature, its enabled API, and feature relationships (including empty default features).
- [ ] Documentation builds without warnings; the curated feature sets and Clippy still pass.
- [ ] No stable documentation links to `.scratch` or `.tmp`.

## Comments

Rustdoc and focused Clippy passed. The curated test run timed out, and workspace Clippy reported lints in the unchanged filesystem memory transport test helper.
