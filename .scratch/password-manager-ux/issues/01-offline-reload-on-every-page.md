# 01: Reload every page offline

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User can reload or open any page of the app without a network. Today `/settings`, `/trash`, `/tools/generate`, and `/tools/export` show the browser's network error page.

## Acceptance checks

- [x] After offline setup, every app route loads offline from a direct visit and from a reload.
- [x] A missing or damaged asset still gives the existing recovery message. The worker does not mix deployments.
- [x] The published build with a base path has the same behavior.
- [x] The offline browser suite covers each top-level route.

## Scope and evidence

The worker serves the shell only for the root and vault routes. Logger already serves it for every navigation. Do not change the update policy.

## Comments

2026-12-31: The worker serves the cached shell for every navigation. Two more defects are fixed:

- `app/env.js` was not in the offline cache, because SvelteKit does not list it in `build`. The shell imports it, so the app did not start offline when the browser HTTP cache did not have the file. The base-path test found this.
- `<base>/index.html` showed a 404, because the `reroute` hook ignored the base path.

Evidence: `tests/offline-routes.ts` opens and reloads each route offline, and checks the recovery message with a missing shell while a newer copy is available online. `offline.spec.ts` runs it at the root (15 passed). `apps/pages/tests/shared-origin.spec.ts` runs it under a base path (3 passed). The two route tests also passed with an `OF_PAGES_BUILD=true` build that used `404.html` as its index, as the Pages assembler does. The extension suite passed (30, 1 skipped). Unit tests, lint, check, and `check:docs` passed.

Limits: port 4173 was in use by another worktree, so the offline suite ran with the same configuration on port 4573. A missing script file has no browser test; that worker code did not change. Not run: the deployed GitHub Pages site, Firefox, WebKit, sync, share, devices, and native-vault suites.

Known problem, not from this change: the Bitwarden transfer test can fail at "CSV supports only logins and secure notes". Export order follows random item IDs, so the passkey message can come first.
