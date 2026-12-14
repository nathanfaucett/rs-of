# 02: Default new Meals Logs to one photo

**What to build:** A User who creates a new Meals Log must add exactly one photo to each Entry. The image control communicates the one-photo limit, accepts one image, and rejects another without replacing the first. Existing Logs and other Templates retain their current configuration.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: resolved

## Scope and non-goals

Change the image default copied from the Meals Template from a minimum of one and maximum of four to a minimum and maximum of one. Keep the field required and reuse existing image-count validation. Do not migrate existing Logs, rewrite historical Entries, change other Templates, alter application-wide attachment limits, or change SQL, File System, API, or synchronization contracts.

## Dependencies

None. The existing Template instantiation and image validation paths provide the complete behavior.

## Acceptance checks

- [x] A newly instantiated Meals Log has a required image field with minimum one and maximum one.
- [x] The new Entry form visibly communicates the one-photo limit and rejects an empty save.
- [x] One photo can be previewed, captioned, saved, displayed in history, and reopened after offline reload.
- [x] An attempted second photo produces a clear limit message and leaves the first photo and the rest of the Entry draft intact.
- [x] Existing Logs keep their saved image configuration and historical Entries; Diary, Walks, Kick Counts, and Bowel Movements defaults are unchanged.
- [x] The existing production-build offline Playwright workflow verifies these outcomes through public UI behavior without adding a lower-level test seam.

## Current evidence and qualification limits

The Meals Template image field in `apps/logger/src/lib/domain/templates.ts` now copies a minimum and maximum of one. The field stays required. Only new Meals Logs change: existing Logs, other Templates, historical Entries, and attachment metadata are untouched. The image control in `apps/logger/src/lib/ui/ImageInput.svelte` shows the count against the configured limit and rejects an extra image with the existing limit message, so no second photo replaces the first.

The production-build offline Playwright workflow passes in Chromium. The Meals workflow rejects an empty save with `Photo needs at least 1 image.`, shows the one-photo limit, accepts and captions one photo, rejects a second with `At most 1 image per Entry (application limit 10, 5 MiB each).` while keeping the first photo and the rest of the draft, and keeps the saved photo after an offline reload. No lower-level test seam was added.
