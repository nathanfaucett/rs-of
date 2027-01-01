# 03: Stop the browser from deleting local vaults

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Vaults already stay in the browser. When a User creates or opens a vault, the app requests persistent storage, so that the browser does not delete the vault automatically.

## Acceptance checks

- [x] Creating or opening a vault requests persistent storage if the browser has not granted it.
- [x] The app makes no request when storage is already persistent, and at most one request in each page session.
- [x] A refusal, an error, or an unsupported browser does not block or delay any vault action.
- [x] Browser tests cover a granted and a refused request.

## Scope and evidence

Browser storage is "best effort" by default, so a browser can delete it when disk space is low. Chromium reported `persisted: false`, and no code requests persistence. This does not move or upload data. Do not add a Settings status; ticket 04 tells Users when no other copy exists. Chrome decides without a prompt, but Firefox can ask the User.

## Comments

- `vault.svelte.ts` makes the request after a vault opens and does not wait for the answer. A page session is one page load, so a refused request is made again after a reload.
- `tests/offline.spec.ts` controls the browser answer: granted, refused, error, unsupported, and no answer. Five of these six tests failed before the change. The unsupported case passed before and after.
- A temporary check used the real Chromium storage API in a normal profile. With permission, storage was already persistent and the app made no request. Without permission, the app made one request, Chromium refused it, and the vault opened.
- Passed on the merged branch: lint, check, unit tests (347), offline suite (25), docs check. The extension suite (30, 1 skipped) passed before the last two integration merges.
- Under high machine load, other offline runs failed in tests that this ticket did not add. The 30-item import took more than its 5-second limit in three runs, but passed 4 of 4 times alone. The offline reload test timed out once. The Bitwarden CSV test failed once on the random item order that ticket 08 records.
- Not run: share, sync, devices and native suites, Firefox (including its permission prompt), WebKit, and Android.
