# 04: Enable Storage inventory on existing Installations

Status: ready-for-agent
Work status: resolved

**What to build:** After an authorized, explicit upgrade, an existing Management administrator can open the Storage inventory without reinstalling or recreating data.

**Blocked by:** [01: View SQL database inventory](01-sql-inventory.md)

- [x] Provide and document an explicit, repeatable upgrade for retained Management policy. Add `storage.catalog.read` to the intended existing `admin` role on `of:management`; do not change IdP policy or existing Storage content access.
- [x] Preserve current role assignments and custom grants. Do not recreate removed roles or assignments, or restore a grant revoked after the upgrade when the upgrade is retried.
- [x] Real-backend tests verify that a retained Management administrator can load the inventory after the upgrade, that retries are safe, and that intentional denials and unrelated grants remain unchanged.

**Scope and limits:** No broad legacy policy migration or grant to a legacy IdP policy. Verify the upgrade with the SQL inventory; filesystem and KV support are not prerequisites. See the [spec](../spec.md).
