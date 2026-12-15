# 01: Create a Log in a dialog

**What to build:** A User starts a new Log from anywhere in the app. The template
gallery and the blank-log form open in a dialog over the current page, and the
User stays on the Logs list until the Log exists.

**Blocked by:** None.

**Status:** ready-for-agent

Work status: resolved

Prior art: the review in `of/.tmp/modal-page-review/logger.md` and the Create User
dialog in the management app.

## Scope and non-goals

Move the template gallery and blank-log form from the `/logs/new` page into a
`Dialog` over the Logs list. Host one dialog in `AppShell` so the sidebar button,
the mobile tab, the list header action, and the empty state all open the same
dialog. Creating a Log navigates to its history, as before. Do not change the
templates, the store, the reminder defaults, or the Log Settings page.

## Dependencies

None. The `Dialog` primitive in `@ofsdk/ui` already gives a backdrop, Escape,
focus trap, and a close button; management uses the same pattern for Create User.

## Acceptance checks

- [x] Every New Log entry point opens one dialog with the template gallery and the blank form.
- [x] Choosing a template or creating a blank Log navigates to that Log's history.
- [x] Escape, Cancel, or the backdrop closes the dialog and leaves the Logs list unchanged.
- [x] The `/logs/new` route no longer exists.

## Current evidence and qualification limits

`apps/logger/src/lib/ui/CreateLogDialog.svelte` carries the moved gallery and
form. `apps/logger/src/lib/state/create-log-dialog.svelte.ts` holds the open
state so `AppShell` hosts one dialog. `apps/logger/src/lib/ui/AppShell.svelte`
opens it from the sidebar button and the mobile tab. `apps/logger/src/routes/(app)/+page.svelte`
opens it from the header action and the empty state. The
`apps/logger/src/routes/(app)/logs/new/` directory is deleted.

Browser validation on the local dev server proved template creation and blank
creation from the dialog, both entry points, and Escape closing the dialog with
the Logs list unchanged. Browser validation also found one defect: the dialog
stayed open over the history of the Log it had just created. The dialog now
closes before the navigation.

The production-build offline Playwright workflow passes (28 tests). The
devices workflow passes (5 tests). Native camera and physical Device checks are
outside this work.
