# 04 — Document packages and application workflows

Status: ready-for-agent
Work status: open

**Blocked by** None

**What to build** — Developers can use each package and run a first task in each app.

Follow the [M1 specification](../spec.md) for scope, exclusions and verification. Keep product behavior unchanged.

## Current evidence and limits

Management and Pages lack app guides. Several clients lack usage examples. SQL and Password Manager bury setup in reference material. Recheck against the implementation checkout.

## Acceptance checks

- [ ] Cover all JavaScript manifests, including nested examples. Add Management and Pages guides. Give each app a short launch and first task. Keep native crate guides in ticket 03.
- [ ] Show real imports, initialization, use, expected output and cleanup. Check generated clients against OpenAPI. Distinguish private workspace builds from published artifacts. Move long reference sections to linked guides and preserve incoming links.
- [ ] Build and type-check consumers. Run package examples and app procedures. Verify offline persistence, explicit linking, restore and Logger image sync with existing browser and real backend scenarios.
- [ ] Complete the specification’s example and API checks for this scope. Record results and remaining limits.

## Comments
