# 03: Use one filesystem metadata representation

**What to build:** Filesystem metadata uses Blob JSON for both writing and reading. Alternate JSON values are invalid input and are not converted.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Current metadata writes produce Blob JSON and current reads round-trip it correctly.
- [x] Alternate JSON representations fail closed without metadata changes.
- [x] The legacy decoder branch and positive legacy-read test are removed.
- [x] Focused filesystem tests validate current reads, writes, and rejection behavior.

## Comments

Resolved. Blob JSON is the only metadata representation; alternate JSON is rejected. Filesystem: 82 tests and all four feature-powerset configurations passed.
