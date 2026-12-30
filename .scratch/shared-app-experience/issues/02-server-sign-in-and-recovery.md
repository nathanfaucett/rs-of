# 02: Make server sign-in predictable and recoverable

Status: ready-for-agent

Work status: resolved

Blocked by: None (can start immediately)

Spec: [Shared app experience](../spec.md)

## What to build

Show what sign-in changes before a User starts it. Give the apps shared progress and error presentation, and give Password Manager and Logger a way back to local work. Remove duplicated Node URL preference code in the two local-first apps as part of the same flow.

## Acceptance checks

- [x] Before sign-in, Password Manager explains that a local vault is not uploaded until linked. Logger explains that the first account can claim and sync the default workspace. A signed-out Logger workspace still identifies its owner when known.
- [x] Password Manager and Logger use the same Node URL preference mechanics. Existing keys, defaults, validation, reset behavior, SDK session reactions, and OAuth Client contexts stay unchanged.
- [x] Callback progress is announced and retry does not start duplicate sign-ins. Failure offers retry and a return to local work in the local-first apps. Management keeps its redirect and popup completion behavior and does not offer a local-data fallback.
- [x] Focused preference tests cover invalid values, persistence, reset, and app-key isolation. Browser checks cover callback failure, retry, and return to local work.

## Comments

Shared preference tests passed. Chromium covered failed callbacks, retry, progress, and local return in both apps. Password Manager also verified invalid Node URL focus and error text. Management retains its own completion logic.
