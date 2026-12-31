# 08: Make item details easy to scan

Status: ready-for-agent

Work status: resolved

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User sees the name, username, password, and website first, each with small Show and Copy buttons beside the value.

## Acceptance checks

- [x] The fields appear before folder, dates, and history.
- [x] Empty sections and the default match rule are not shown.
- [x] Icon buttons have names, visible focus, and a touch size that suits a phone.
- [x] Copy feedback appears near the field and does not move the other fields.
- [x] Launch works for a saved host without a scheme and uses HTTPS. Unsafe schemes stay blocked.
- [x] The vault page has one page heading. All item types use the new layout.

## Scope and evidence

The app gives no Launch action for a host without a scheme, and the vault page has no `h1`. Create the reusable copy control here.

## Comments

- `CopyButton.svelte` is the reusable copy control. It places its message in the nearest `relative` ancestor; `messageClass` changes the position. The message clears after 5 seconds.
- `tests/typed-items.spec.ts` checks field order, empty sections, match rule, one `h1`, 44 px copy buttons, keyboard copy and unchanged field positions at 1280, 1024, 390 and 320 px. Screenshots were inspected in light and dark mode.
- `secret-detail.test.ts` checks HTTPS launch for hosts without a scheme and blocked unsafe values.
- Passed: lint, check, unit tests (331), offline suite (10), extension suite (30, 1 skipped), docs check. The offline suite ran on port 4198, because another process held port 4173.
- Not run: share, sync, devices and native suites, Android, Linux, Firefox, WebKit, and a screen reader.
- The Bitwarden test in `offline.spec.ts` failed once. CSV export reports the first unsupported item in random ID order, so its message can change. This ticket did not change that code.
