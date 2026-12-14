# 02: Default new Meals Logs to one photo

**What to build:** A User who creates a new Meals Log must add exactly one photo to each Entry. The image control communicates the one-photo limit, accepts one image, and rejects another without replacing the first. Existing Logs and other Templates retain their current configuration.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: open

## Scope and non-goals

Change the image default copied from the Meals Template from a minimum of one and maximum of four to a minimum and maximum of one. Keep the field required and reuse existing image-count validation. Do not migrate existing Logs, rewrite historical Entries, change other Templates, alter application-wide attachment limits, or change SQL, File System, API, or synchronization contracts.

## Dependencies

None. The existing Template instantiation and image validation paths provide the complete behavior.

## Acceptance checks

- [ ] A newly instantiated Meals Log has a required image field with minimum one and maximum one.
- [ ] The new Entry form visibly communicates the one-photo limit and rejects an empty save.
- [ ] One photo can be previewed, captioned, saved, displayed in history, and reopened after offline reload.
- [ ] An attempted second photo produces a clear limit message and leaves the first photo and the rest of the Entry draft intact.
- [ ] Existing Logs keep their saved image configuration and historical Entries; Diary, Walks, Kick Counts, and Bowel Movements defaults are unchanged.
- [ ] The existing production-build offline Playwright workflow verifies these outcomes through public UI behavior without adding a lower-level test seam.

## Current evidence and qualification limits

The review confirmed that Meals currently requires one photo and permits four, while new custom image fields already default to a maximum of one. Template configuration is copied at Log creation. No runtime validation was run during the review.
