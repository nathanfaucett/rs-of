# Passkeys, save redirects, biometric unlock, and browser coverage

Status: needs-triage

## User outcome

Use the extension for more sign-in flows without saving credentials to the wrong site.

## Scope and non-goals

Define passkey create and use, save offers across redirects, biometric unlock, and a named supported browser matrix. Do not infer support for all sites.

## Acceptance checks

Verify passkey create and use on named targets, save across approved redirects with no stale or wrong-site offers, biometric lock and fallback, and packaged install and fill on each named browser.

## Dependencies

Vault item and passkey design, browser and OS capability review, and test sites and profiles.

## Current evidence and limits

Save offers can carry through one same-origin server redirect in the same tab if it commits within five seconds. Offers expire after 30 seconds and require explicit confirmation. Local Chromium tests cover the allowed flow and reject cross-origin, leave-and-return, and late redirects. Passkeys, biometric unlock, live sites, and other browsers remain unqualified.
