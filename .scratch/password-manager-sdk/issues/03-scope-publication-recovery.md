# 03: Isolate interrupted SQL publication from vault identity

Status: ready-for-agent

Work status: resolved

**What to build:** An interrupted publication can recover only against its original destination and exact operation receipt. A recovery record for another destination does not choose or block the current User/Application namespace. Delete the vault-wide recovery gate; keep recovery within the SDK.

**Blocked by:** 02: Replace Password Manager auth and sync with the public SDK.

- [x] An unrelated record cannot block normal named sync or be retried against the current destination. No User, OAuth Client, or Resource binding is written to vault history. Runtime authorization ignores legacy tags.
- [x] Recovery checks the exact original receipt and the local revision before applying retained history. If either check fails, it does not overwrite newer local history or discard the candidate. A retired session cannot publish under its replacement.
- [x] No persisted-data migration, compatibility reader, or versioned recovery path. Leave retired records and staged data untouched; do not import, silently replay, or erase them. Do not treat an unresolved current publication as successful.
- [x] Public SDK checks exercise interrupted publication, lost receipts, failed local save, changed local revision, replacement session, and another namespace. Preserve existing real-backend ciphertext and restore coverage.

## Comments

Recovery retains the candidate and reports a destination-specific block when the exact receipt is unavailable. The sync SDK tests and focused real-backend restore checks passed.
