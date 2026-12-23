# Exact Bitwarden fixtures and round trips

Status: needs-triage

## User outcome

Know which released Bitwarden formats preserve personal vault data.

## Scope and non-goals

Use synthetic exports from a named Bitwarden release. Cover personal plaintext JSON, password-protected JSON, and CSV. Organization formats are separate.

## Acceptance checks

Import exact fixtures, export them back into the named Bitwarden clients, and compare data in both directions. Check the documented loss guards and no-write failures. Record versions and expected format omissions.

## Dependencies

Released Bitwarden clients and clean profiles; add typed cases with issue 01.

## Current evidence and limits

Tests cover the published personal CSV example and synthetic JSON based on Bitwarden Desktop `2026.11.2` export models. These are not exports captured from a released client. The published JSON templates include placeholder values or unsupported reprompt settings; do not use them as evidence of a successful client round trip.

The [CLI harness](../../../apps/password-manager/docs/bitwarden-cli-harness.md) pins `2026.11.0`, needs two empty disposable accounts, and compares values and folder membership rather than IDs. It can also generate released fixtures. The offline seed run does not launch Bitwarden. The live tests still need a disposable server. Extend the released JSON seed to include typed items before claiming compatibility for them.
