# Bitwarden parity follow-up

Status: needs-triage

## Outcome

Move personal vault data without silent loss and make browser login workflows reliable. This is reference-app follow-up, not a prerequisite for the [north-star workflow](../../docs/goal.md#north-star-workflow) or a claim of production parity.

## Scope and acceptance

Use the numbered issues for scope, dependencies, and acceptance checks. Use Bitwarden password-protected JSON for clean-vault recovery. Trash and attachments do not transfer. Do not expand support claims until the corresponding workflows pass on the named formats, sites, and platforms.

## Current evidence and limits

Personal plaintext and password-protected JSON cover logins, secure notes, cards, identities, and SSH keys. The native backup format has been removed. CSV covers logins and secure notes and rejects typed items rather than dropping them. The unpacked Chromium extension can carry a save offer through one timely, same-origin server redirect. The [scope document](../../apps/password-manager/bitwarden-scope.md) sets sharing, TOTP, and platform limits.

The clean-vault web transfer runs on local Chromium, Firefox, and WebKit. A separate Chromium extension test transfers encrypted JSON between clean profiles. These tests and independent crypto fixtures do not establish compatibility with a released Bitwarden client or live sites. Personal JSON preserves Bitwarden passkeys on login items. CSV rejects them. Released-client runs, organization and attachment transfer, passkey creation and sign-in, biometric unlock, and non-Chromium extensions remain open.
