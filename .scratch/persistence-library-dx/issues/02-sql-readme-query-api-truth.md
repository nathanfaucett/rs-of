# 02: SQL TypeScript README matches shipped query API

**What to build:** a new consumer can copy the SQL package's documented query examples and have them compile and run against the shipped package. The public-interface and typed-read sections describe the actual parser-based execution and raw execution methods; documented aliases that do not exist are removed; one canonical call shape is presented. Documentation only; no API changes.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

Work status: resolved

- [ ] Every documented SQL client, transaction, and database method exists in the shipped package with the documented signature.
- [ ] README examples type-check and run as written.
- [ ] The documented query call shapes are exercised by the SQL example application smoke test or package browser tests.
- [ ] SQL package build, type check, lint, and Playwright tests pass.

## Comments

SQL Chromium passed in workspace and packed builds; the README examples also compiled and ran in Chromium during ticket validation.
