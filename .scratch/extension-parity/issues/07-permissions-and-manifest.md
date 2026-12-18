Status: ready-for-agent
Work status: open

# 07 — Permissions, manifest, and update path

## User outcome

I install an extension that asks for the permissions it needs and no more. The install and
the update give me a clear picture, and an update keeps my vault and my settings.

## Scope

- Set the manifest permission set for the whole feature: local storage, unlimited storage,
  alarms, context menus, tab or active tab access for current-tab fill, and the identity
  permission only if issue 06 chooses the external authorization flow.
- Keep the WebAssembly allowance that the SQL WASM bundle needs.
- Keep broad host permissions out. The content script matches the pages the user visits, and
  the install names the permission set.
- Set the toolbar action, the icon badge, and the keyboard commands.
- Prove the update path: a profile with an old extension build updates to a new build, and
  the vault data and the lock settings survive.
- Keep the extension build output and the web build output separate, as they are today.

## Non-goals

- No broad host permission request.
- No native messaging and no external native component.
- No new publishing or store policy. The unp bug list stays as it is.

## Acceptance checks

- The extension acceptance seam proves: the manifest declares the decided permission set and
  no more; a profile that carries a vault and a lock setting survives an update to a
  rebuilt extension; the badge responds to the current tab; the keyboard command opens the
  menu.
- The unit seam or a manifest check proves the produced manifest carries the expected keys.
- The extension acceptance suite passes.

## Dependencies

- 01, 03, 05, and 06. The permission set follows the features.

## Current evidence or qualification limits

- The permission review is a manual read of the produced manifest in CI. It is not a browser
  store review.
- The update test covers a local rebuild. It does not cover a store update.
