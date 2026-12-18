Status: ready-for-agent
Work status: resolved

# 08 — Extension acceptance seam in CI

## User outcome

The maintainer gets one test that loads the real unpacked extension into a real browser and
drives worker, content script, popup, and page as one system. A broken extension fails the
build.

## Scope

- Extend the existing extension acceptance suite: real headless Chromium, real unpacked
  extension, real background worker, real content script, local fixture pages with real
  login forms, and one fixture page with a strict Content Security Policy.
- Cover the system behavior end to end: create and unlock in the popup, unlock survives a
  popup close, a fill on a page, a save on submit, an update on a password change, auto-lock
  after the deadline, lock on worker termination, quick fill from the popup, and the context
  menu generator.
- Keep the two existing extension checks (selector render, create/use/unlock) working.
- Add the suite to CI, so a build that produces a broken extension fails.
- Keep the suite independent of any service: it must pass with no Sync Server, as the
  current suite does.

## Non-goals

- No new seam type. The unit seam stays for pure logic, and the real-backend seams stay for
  synchronized behavior.
- No claim from this suite alone about sync, production use, or other browser engines.
- No change to the web application or the web application test suites.

## Acceptance checks

- The suite passes with the real unpacked extension, and it fails when the worker or the
  content script is removed from the extension.
- CI runs the extension build and the extension acceptance suite on pull requests.
- The suite runs without a Sync Server and without network access beyond loopback.

## Dependencies

- 01 for the worker, and each behavior issue for its own case. This issue delivers the
  harness and the CI wiring first, then each behavior issue adds its case.

## Current evidence or qualification limits

- CI today builds the extension but never loads it. The current suite has two checks and runs
  locally only.
- The qualification is limited to Chromium, real unpacked extension, local fixture pages.

## Comments

- 2026-12-18: Harness and CI wiring landed on the integration branch (`0bd5d451`). The suite
  keeps the two earlier checks and adds checks for the fixture login pages, the deferred
  fields, the autocomplete hints, the strict Content Security Policy page, a modified copy
  of the built extension, the background service worker target, and a second extension
  page. The CI job `extension-acceptance` builds the extension and runs the suite with no
  Sync Server and no network beyond loopback. The proof that the suite fails when the worker
  or the content script is removed lands with 01 (worker) and 03 (content script), which add
  the cases that exercise them.
