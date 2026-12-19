Status: ready-for-agent
Work status: resolved

# 01 — Background service worker session

## User outcome

I unlock my vault once. My unlocked vault stays available while I browse other tabs, and my
fill and save requests are served from one place. When the worker stops, the session stops
with it.

## Scope

- Add the Manifest V3 background service worker of module type, with the WebAssembly
  allowance that the SQL WASM bundle needs.
- Move all vault ownership into the worker: vault list, unlock, create, restore, and the
  decrypted item snapshot of the unlocked vault.
- The action popup becomes a thin client of the worker. It shows the same states it shows
  today (no vault, locked, unlocked) and unlocks through the worker.
- Add a small validated message protocol between the popup, the content script, and the
  worker. Validate every message with the project's schema library. Refuse unknown,
  oversized, and foreign messages.
- Keep the plaintext secret out of extension storage, out of every log, and out of every
  message that a page can observe.

## Non-goals

- No autofill, no form detection, and no content script in this issue.
- No new vault format, item schema, or sync protocol.
- No storage sharing between the extension origin and the web application origin.

## Acceptance checks

- The extension acceptance seam proves: a vault created in the popup survives a popup close
  and reopen; a vault unlocked in the popup is still unlocked in a new popup window; a
  content script request from a fixture page reaches the worker.
- The unit seam proves: malformed, unknown, and oversized messages are refused.
- `pnpm --filter @ofsdk/password-manager test:extension` and the unit suite pass.
- The popup's existing behavior (create, unlock, generator, restore, settings) still works
  through the worker.

## Dependencies

- 08 (the extension acceptance seam) for the proof that the worker truly runs.
- The existing vault core module and the browser SQL facade, reused as they are.

## Current evidence or qualification limits

- Today the extension has no background worker, and the whole application runs inside the
  popup. Vault data lives in the extension origin's IndexedDB.
- The claim is limited to Chromium, real unpacked extension, real worker.

## Comments

Chromium acceptance covers worker ownership, popup reopen, lock ordering, and encrypted backup restore.
