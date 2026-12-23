# Bitwarden parity follow-up

Status: needs-triage

## Outcome

Move personal vault data without silent loss and make browser login workflows reliable. This is reference-app follow-up, not a prerequisite for the [north-star workflow](../../docs/goal.md#north-star-workflow) or a claim of production parity.

## Scope and acceptance

Use the numbered issues for scope, dependencies, and acceptance checks. Keep plaintext transfer separate from native encrypted recovery. Do not expand support claims until the corresponding workflows pass on the named formats, sites, and platforms.

## Current evidence and limits

Personal plaintext JSON covers logins, secure notes, cards, identities, and SSH keys. CSV covers logins and secure notes and rejects typed items rather than dropping them. The unpacked Chromium extension can carry a save offer through one timely, same-origin server redirect. The [scope document](../../apps/password-manager/bitwarden-scope.md) sets sharing, TOTP, and platform limits.

Parser tests and local Chromium fixtures do not establish compatibility with released Bitwarden clients or live websites. Released-client round trips, extended file formats, passkeys, biometric unlock, and other browsers remain open.
