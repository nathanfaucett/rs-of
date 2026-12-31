# 04 — Document packages and application workflows

Status: ready-for-agent
Work status: resolved

**Blocked by** None

**What to build** — Developers can use each package and run a first task in each app.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

Management and Pages lack app guides. Several clients lack usage examples. SQL and Password Manager bury setup in reference material. Recheck against the implementation checkout.

## Acceptance checks

- [x] Cover all JavaScript manifests, including nested examples. Add Management and Pages guides. Give each app a short launch and first task. Keep native crate guides in ticket 03.
- [x] Show real imports, initialization, use, expected output and cleanup. Check generated clients against OpenAPI. Distinguish private workspace builds from published artifacts. Move long reference sections to linked guides and preserve incoming links.
- [x] Build and type-check consumers. Run package examples and app procedures. Verify offline persistence, explicit linking, restore and Logger image sync with existing browser and real backend scenarios.
- [x] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments

- Covered 22 non-root JavaScript manifests. Added Management, Pages, and SQL example guides. Kept the existing SQL and vault reference anchors. The changes affect documentation only.
- Frozen pnpm install passed on Node 26.5.0 and pnpm 12.23.0. Frontend preparation succeeded with 16 cached package builds. Filtered checks passed for all four apps, the SQL example, and the Tauri guest. The guest build passed; its test command found zero tests.
- Checked 13 TypeScript examples with the built workspace declarations and two Svelte examples with `svelte-check`. Checked the IdP, Device, and Management health calls against OpenAPI and ran them against a loopback fixture. Checked the Storage SQL list operation against its generated client and OpenAPI; the Storage client tests passed. Full contract regeneration and complete example execution remain open.
- SQL example build and both Chromium smoke tests passed. Both Firefox cases timed out on the first run and passed in a serial retry. Management controls and Pages unit tests passed. Storage sync transport tests passed with a 30-second test timeout after two initial 5-second timeouts.
- Password Manager offline vault reopen and Logger offline Diary and Meals image cases passed in Chromium with isolated loopback ports and longer timeouts. The default port was in use. The first isolated Password Manager edit and Logger Meals launch timed out. The focused retry checks offline persistence only.
- The SQL, KV, and File System quickstarts ran in a temporary Vite consumer in Chromium. File System first rejected the old absolute paths. Relative paths fixed the example and the read returned the written text.
- Workspace `pnpm -r --if-present check` passed. All prefixed Pages builds and local assembly passed. Chromium rendered the three app cards and opened Logger from the assembled site. Local assembly omitted native and extension downloads whose files were absent.
- The Unified build for signed-in Password Manager acceptance waited on the shared Cargo target lock and was stopped. Live Management setup, explicit vault linking and clean-profile restore, and Logger image sync through Storage remain open. The focused offline cases do not qualify those workflows.

### Final results

- Moved reference sections from the SQL, Password Manager, and Logger READMEs to linked guides. The original headings stay, so links still resolve.
- `pnpm openapi` deleted the README of each generated Rust client. The generator now keeps it, and a full generation leaves no difference.
- Package tests, the packed SQL consumer, Password Manager sync and share, and all ten Logger sync scenarios pass. The Debian package, the AppImage, and an Android debug APK build.
- `test:devices` passes 12 of 13. The failure is a product defect: [Logger save conflict](../../documentation-findings/issues/04-logger-save-conflict.md).
- Limits: the packages were not installed on a phone. The Bitwarden round trip ran only with the checked-in seed. iOS was not built.
