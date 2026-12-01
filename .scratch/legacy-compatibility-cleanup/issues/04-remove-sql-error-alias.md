# 04: Remove the SQL Error compatibility alias

**What to build:** SQL consumers use the explicit `SqlError` or `DbError` names. The backward-compatible `Error` export no longer shadows the platform error type.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] The compatibility alias is removed from the public SQL package.
- [x] All affected consumers import and use the explicit current error type.
- [x] Current error wrapping and classification behavior is unchanged.
- [x] Filtered SQL and dependent build, test, lint, and type checks pass.

## Comments

Resolved. The SQL Error alias is removed and consumers use explicit error types. SQL and dependent package checks passed. The separate test:package tarball omission remains a qualification limit.
