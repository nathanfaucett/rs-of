# 04: Remove the SQL Error compatibility alias

**What to build:** SQL consumers use the explicit `SqlError` or `DbError` names. The backward-compatible `Error` export no longer shadows the platform error type.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The compatibility alias is removed from the public SQL package.
- [ ] All affected consumers import and use the explicit current error type.
- [ ] Current error wrapping and classification behavior is unchanged.
- [ ] Filtered SQL and dependent build, test, lint, and type checks pass.
