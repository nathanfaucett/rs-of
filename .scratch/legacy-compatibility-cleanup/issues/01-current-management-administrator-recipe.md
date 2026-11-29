# 01: Require the exact current Management administrator recipe

**What to build:** Management accepts only the exact current administrator recipe during initial provisioning and exact current retries. Previous receipts fail closed without changing Roles, Permissions, or assignments.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] Previous administrator inventories are rejected without provisioning or repairing policy.
- [ ] Exact current-receipt retries remain idempotent and do not duplicate grants.
- [ ] The previous-inventory compatibility branch, positive legacy test, and obsolete guidance are removed.
- [ ] Focused Management tests prove current provisioning, exact retry, rejection, and non-modification.
