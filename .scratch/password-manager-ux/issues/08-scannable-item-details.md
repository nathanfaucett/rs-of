# 08: Make item details easy to scan

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

A User sees the name, username, password, and website first, each with small Show and Copy buttons beside the value.

## Acceptance checks

- [ ] The fields appear before folder, dates, and history.
- [ ] Empty sections and the default match rule are not shown.
- [ ] Icon buttons have names, visible focus, and a touch size that suits a phone.
- [ ] Copy feedback appears near the field and does not move the other fields.
- [ ] Launch works for a saved host without a scheme and uses HTTPS. Unsafe schemes stay blocked.
- [ ] The vault page has one page heading. All item types use the new layout.

## Scope and evidence

The app gives no Launch action for a host without a scheme, and the vault page has no `h1`. Create the reusable copy control here.

## Comments
