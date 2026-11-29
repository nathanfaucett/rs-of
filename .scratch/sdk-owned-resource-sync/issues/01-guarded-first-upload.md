# 01: Connect local data to Storage

**What to build:** A User can connect an offline vault database to Storage after reviewing the Installation, account, and destination. The sync SDK owns keyed Resource registration, guarded upload, and the verified binding. This is the first browser SQL path in the [spec](../spec.md).

**Blocked by:** None (can start immediately).

Status: ready-for-agent
Work status: resolved

- [x] Local CRUD works without sign-in. Sign-in, SDK construction, and destination review do not create a Resource or send history.
- [x] Approval uses the captured verified context and stable creation key. Retries use the same Resource; a denied, fenced, or unavailable destination does not authorize a replacement. The User does not enter or confirm a raw ID.
- [x] Only the guarded publish reply authorizes saving the binding. Lost replies and existing history cannot authorize a binding or unguarded retry. After a confirmed publish and failed local save, retry saves only the binding in the original session.
- [x] The binding uses one new format, with no version or old-format reader. Upload leaves sync detached. Sign-out or context change fences stale work.
- [x] Test the public SDK and the real-backend Password Manager flow, including lost receipt and failed local save. Confirm Storage has ciphertext and no plaintext secrets or master password. Existing transport coverage does not qualify the new lifecycle.

## Comments

Resolved on `sdk-owned-resource-sync`. Chromium coverage is limited to unified Storage; other browsers and two-Device convergence are not qualified.
