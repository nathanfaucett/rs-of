# Exact Bitwarden fixtures and round trips

Status: needs-triage

## User outcome

Know which released Bitwarden formats preserve personal vault data.

## Scope and non-goals

Use secret-free exports from named Bitwarden releases. Cover JSON and personal CSV; do not broaden the support claim to encrypted or organization formats.

## Acceptance checks

Import exact fixtures, export them back into the named Bitwarden clients, and compare data in both directions. Check the documented loss guards and no-write failures. Record versions and expected format omissions.

## Dependencies

Released Bitwarden clients and clean profiles; add typed cases with issue 01.

## Current evidence and limits

Tests cover the published personal CSV example and synthetic JSON based on Bitwarden Desktop `2026.11.2` export models. These are not exports captured from a released client. The published JSON templates include placeholder values or unsupported reprompt settings; do not use them as evidence of a successful client round trip.

Use Bitwarden Desktop `2026.11.2` or record another exact release. Start with a clean profile and a dedicated test vault. Create synthetic records and export JSON and CSV, then import them into an empty `of` vault. Export from `of`, import into a second empty Bitwarden vault, and compare values and folder membership rather than IDs. For CSV, use only representable logins and notes, and omit timestamps from the comparison. Run a separate mixed-file rejection test to verify nothing was written. Do not use a real vault to qualify transfer.
