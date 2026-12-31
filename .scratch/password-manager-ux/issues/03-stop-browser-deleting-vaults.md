# 03: Stop the browser from deleting local vaults

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Vaults already stay in the browser. When a User creates or opens a vault, the app requests persistent storage, so that the browser does not delete the vault automatically.

## Acceptance checks

- [ ] Creating or opening a vault requests persistent storage if the browser has not granted it.
- [ ] The app makes no request when storage is already persistent, and at most one request in each page session.
- [ ] A refusal, an error, or an unsupported browser does not block or delay any vault action.
- [ ] Browser tests cover a granted and a refused request.

## Scope and evidence

Browser storage is "best effort" by default, so a browser can delete it when disk space is low. Chromium reported `persisted: false`, and no code requests persistence. This does not move or upload data. Do not add a Settings status; ticket 04 tells Users when no other copy exists. Chrome decides without a prompt, but Firefox can ask the User.

## Comments
