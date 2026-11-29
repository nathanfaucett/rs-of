# 03: Restore synced data on a fresh browser

**What to build:** A signed-in User can find the current keyed Resource and restore an encrypted vault on a fresh browser without an ID. See the [spec](../spec.md).

**Blocked by:** [01: Connect local data to Storage](01-guarded-first-upload.md).

Status: ready-for-agent
Work status: resolved

- [x] Find only the exact Application creation key in the captured verified context. Discovery and review are read-only. Do not match names, list legacy candidates, or create a Resource.
- [x] On consent, use read-only Pull. Atomically save the restored history and new verified binding only if the local database still has no retained SQL history. A retained schema or deletion blocks fresh restore.
- [x] Keep sync detached. The User can unlock restored vaults with their existing passwords. Denial, missing Selection, unavailable Storage, or changed local state cannot trigger replacement, a write-capable fallback, or a partial restore.
- [x] Test a fresh browser and negative restore cases against the real backend. Assert that restore writes no remote history. Qualify browser SQL only.

## Comments

Resolved on `sdk-owned-resource-sync`. Qualified for browser SQL on Chromium with unified Storage. Standalone cold Storage, other browsers, KV, and filesystem restore are not qualified.
