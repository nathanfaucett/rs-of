# Typed vault items

Status: needs-triage

## User outcome

Preserve cards, identities, and SSH keys as typed items rather than flattening them into notes.

## Scope and non-goals

Add native editing, display, and plaintext JSON transfer for these types. Passkeys and CSV expansion are separate.

## Acceptance checks

Create, edit, import, and export each type. Compare all supported fields and reject unsupported fields without a partial import.

## Dependencies

Vault item model and editor; exact Bitwarden fixtures in issue 02.

## Current evidence and limits

Implemented native creation, editing, display, filtering, and personal plaintext and password-protected JSON for cards, identities, and SSH keys. The Chromium transfer test covers atomic rejection of unsupported fields and a JSON export after lock and unlock. CSV rejects active typed items. Released-client qualification remains in issue 02.
