# 05: Export a protected file by default

Status: ready-for-agent

Work status: open

Blocked by: None

Spec: [Make Password Manager safe and fast for daily use](../spec.md)

## What to build

Export starts with password-protected Bitwarden JSON. A User must choose an unencrypted format and see a clear warning before download.

## Acceptance checks

- [ ] Export opens with the protected format selected.
- [ ] JSON and CSV exports show a visible warning that names the risk.
- [ ] Import still starts with a format that suits a normal Bitwarden export.
- [ ] A protected file from vault A imports into a new vault B, offline.

## Scope and evidence

The two pages share one form, so set the default by mode. No file format change.

## Comments
