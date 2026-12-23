# Encrypted, shared, and attachment transfer

Status: needs-triage

## User outcome

Transfer data that personal plaintext exports do not include.

## Scope and non-goals

Define separate support for Bitwarden encrypted exports, organization or collection data, and attachments. Do not reuse native encrypted recovery as a Bitwarden format or silently convert sharing permissions.

## Acceptance checks

Test each accepted format against a released client. Check credential errors and atomic rejection. Verify attachment bytes and metadata and show which sharing relationships transfer or cannot transfer.

## Dependencies

Issue 02, format and authorization decisions, and an attachment storage design.

## Current evidence and limits

These transfers are not implemented. Keep these paths separate:

- [Encrypted export](https://bitwarden.com/help/encrypted-export/): password-protected JSON is portable with the export password. Account-restricted JSON requires the originating account or organization and its original encryption key. Use Bitwarden for authorized re-import of account-restricted files. Do not treat native encrypted recovery as either Bitwarden format.
- [Organization JSON](https://bitwarden.com/help/export-organization-items/): collection memberships are data, not permissions. The format does not carry member or group grants. Do not create Storage Resource Grants from this export.
- [Individual ZIP](https://bitwarden.com/help/export-your-data/): contains plaintext JSON and attachment files. The [Bitwarden import guide](https://bitwarden.com/help/import-data/) describes reattaching files individually, not ZIP restore. Keep attachment identity and bytes intact and reject ambiguous matches before claiming ZIP import support.
