Status: ready-for-agent
Work status: resolved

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

- The extension suite checks the produced manifest. It does not check store review or install prompts.
- The update test replaces unpacked files at the same path and restarts Chromium with the same
  profile. The old-version fixture uses the same bundle and storage format. It is not an archived
  prior build or a store update.
- Chromium registers both shortcuts in the test profile. The suite invokes the registered handlers
  and checks the in-page result; native context-menu selection is not tested.

## Comments

Verified a real local unpacked update from main build 0.0.0 to 0.0.1 with the same profile and vault. X11/Xvfb delivered the native fill shortcut in headed Chromium. No store update or native generator shortcut was tested.
