Status: ready-for-agent
Work status: resolved

# 05 — Auto-lock, quick fill, and generator in the extension

## User outcome

The vault locks by itself after the inactivity time I chose, and it locks when the worker
stops. In the popup I search my items and fill the current tab fast. I can also make a
password into a page field with a keyboard shortcut or the context menu.

## Scope

- Move the inactivity lock into the worker. Reuse the existing lock settings (1, 5, 15, 30
  minutes) and the existing inactivity logic. Extend the deadline on activity that reaches
  the worker.
- Map the browser-session choice to "lock when the worker is evicted", and document the
  mapping. Use a one-shot alarm for timed lock, tolerate the platform
  minimum alarm period, and re-check the deadline on every wake. Verify the platform minimum
  period on the target Chromium; do not assume a value.
- Lock the session on worker suspend or terminate. The in-memory key is then gone.
- Keep an explicit lock action in the popup.
- Add quick search and one-click fill for the current tab in the popup, with the same search
  and sort behavior as the full application.
- Add the keyboard command for the fill menu and for the generator.
- Add the context menu entry that fills a generated password into the field under the
  cursor, using the existing generator.

## Non-goals

- No TOTP code generation or code fill.
- No new lock settings values and no change to the stored settings meaning.
- No change to the web application's lock behavior.

## Acceptance checks

- The extension acceptance seam proves: the vault locks after the chosen deadline with no
  activity; a fill request after the lock gets the unlock prompt; a worker termination ends
  the session; the popup lock action ends the session; the popup quick search finds an item
  and fills the current tab; the context menu entry writes a generated password of the
  chosen length into a fixture page field.
- The unit seam proves the deadline logic and the generator's length rules on pure inputs.
- The extension acceptance suite and the unit suite pass.

## Dependencies

- 01, 03, and 04. The lock state belongs to the worker, so it cannot land before the worker.

## Current evidence or qualification limits

- The platform's worker lifetime and alarm period are browser behavior outside the project's
  control. The implementation must record the observed behavior on the tested Chromium and
  must not promise instant lock on every suspend.
- The claim is limited to Chromium.

## Comments

Chromium acceptance covers timed lock, worker termination, and quick fill. Timed mode uses a one-shot alarm; browser-session mode has no keep-alive. The suite exercises the generator and context-menu handlers, not native menu selection.
