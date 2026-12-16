# 06: Node URL health checkpoint

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** 02

A Node URL is accepted only after `/idp/health` and `/storage/health` both answer ok, with the app origin allowed by the Node. The error names the failed paths and the checks the user should make. Save does not change the stored origin on failure.

## Acceptance

- [x] Both endpoints answer ok: the URL is saved.
- [x] Either endpoint fails: the error names both paths and the URL is not saved.
- [x] The probe uses a 5-second timeout and omits credentials.

## Comments

Resolved. `checkNodeHealth` in `apps/logger/src/lib/auth/node-health.ts` GETs both endpoints from the given origin. The Settings page normalizes the value, probes it, and only then calls `application.setNodeOrigin`.

Verified by `node-health.test.ts` and a fresh preview build (a local refusal reports both failed paths; a malformed value reports the format rule).
