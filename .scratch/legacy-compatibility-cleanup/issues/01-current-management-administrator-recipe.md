# 01: Require the exact current Management administrator recipe

**What to build:** Management accepts only the exact current administrator recipe during initial provisioning and exact current retries. Previous receipts fail closed without changing Roles, Permissions, or assignments.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

**Work status:** resolved

- [x] Previous administrator inventories are rejected without provisioning or repairing policy.
- [x] Exact current-receipt retries remain idempotent and do not duplicate grants.
- [x] The previous-inventory compatibility branch, positive legacy test, and obsolete guidance are removed.
- [x] Focused Management tests prove current provisioning, exact retry, rejection, and non-modification.

## Comments

Resolved. Previous administrator receipts are rejected without policy changes; exact current retries remain idempotent. Management suite: 8 passed.
