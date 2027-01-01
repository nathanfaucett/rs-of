# Start Logger offline every time

Status: ready-for-agent

Work status: resolved

Milestone: M2 (offline applications) in the [product goal](../../docs/goal.md)

## Problem Statement

Logger says "Ready for offline use", but it can open as a blank page without a network. The User then cannot read or add records.

The published page imports `app/env.js` before it starts. SvelteKit does not list this file in the service worker's `build` list, so the worker does not cache it. Logger starts offline only while the browser's HTTP cache still has the file.

## Solution

Cache every file that the published page needs to start. Test the published files, not the preview server.

## User Stories

1. As an offline User, I want Logger to open at any time after offline setup, so that I can read and add records.
2. As a User, I want "Ready for offline use" to be true, so that I can trust it before I lose the network.
3. As an offline User, I want to open or reload any Logger page, so that I can continue my work.

## Implementation Decisions

- Use the same solution as Password Manager: add `app/env.js` to the worker's asset list, with the base path.
- The offline check already uses that list, so it then also reports a missing `app/env.js`.
- Do not change the update policy. The worker does not mix deployments.

## Testing Decisions

- `vite preview` renders its own page, which does not import `app/env.js`. A test against it cannot find this defect.
- Test the static build output. The Pages shared-origin suite already does this for Password Manager.
- A test must fail before the fix. Remove the HTTP cache or read the worker cache directly.

## Out of Scope

- Changes to the update policy or to Logger data.
- Management, which has no service worker.

## Evidence

2027-01-01, `main` at `7716351bf`, headless Chromium, static build output on a local file server. Each test did offline setup, closed the browser, stopped the server, and opened the browser again.

| App              | HTTP cache | Result                                  |
| ---------------- | ---------- | --------------------------------------- |
| Logger           | Kept       | Starts                                  |
| Logger           | Removed    | Blank page. `app/env.js` fails to load. |
| Password Manager | Kept       | Starts                                  |
| Password Manager | Removed    | Starts                                  |

Logger showed "Ready for offline use" in both tests. Not tested: the live Pages site, Firefox, and WebKit.
