# 01: Keep an empty vault store ready to restore

Status: ready-for-agent

Work status: resolved

Parent: [M2 spec](../spec.md)

**What to build:** A vault user can visit the empty vault list before sign-in, then restore their remote vault with its existing password. A local-only user can instead create a vault offline. Use the same open Database for both paths. Keep restore eligibility and schema initialization behind the SQL interface; the app supplies the schema and does not call `initialRestoreIsEligible()`.

**Blocked by:** None (can start immediately).

## Acceptance checks

- [x] Opening and listing a fresh store leaves no retained SQL history. Listing it again still returns an empty list.
- [x] The first offline write initializes the schema and saves the vault atomically. A failed create does not return an unlocked handle. Enable or replace the skipped authentication test.
- [x] If an incoming restore and a first local write overlap, revision checks prevent restore from overwriting committed local data. Reuse the public SQL history tests to verify this case.
- [x] In real-backend Chromium, visit the empty vault list before sign-in, restore the remote vault, and unlock it with the existing password.

## Qualification limits

Full SQL package-wide Biome lint remains blocked by existing findings in `browser-tests/select.test.ts` and unrelated portions of `src/database.ts` and `src/schema.ts`. The changed SQL browser tests pass the focused check.

## Comments

- 2026-12-04: Implemented safe SQL schema checks and atomic first writes, plus app and browser restore coverage. SQL browser tests (76), Password Manager tests (178 passed, 3 skipped), app build/check/lint, E2E TypeScript check, the real-backend Chromium restore scenario, and the SQL type check passed.
