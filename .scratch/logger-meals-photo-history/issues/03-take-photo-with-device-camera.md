# 03: Take a photo with the device camera

**What to build:** A User can choose **Take photo** beside **Add image** in an image field. Supported mobile Devices open the native camera with a rear-camera hint. The captured image follows the existing preview, caption, compression, validation, offline save, history display, and synchronization path. Add image remains available as a fallback.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: open

## Scope and non-goals

Add a separate single-image camera input to the shared image control and route its File through the existing attachment workflow. Respect configured image maxima and disabled or busy states. Camera cancellation adds nothing and preserves the draft. Do not build a custom in-browser camera or desktop webcam interface, add video or burst capture, replace the attachment store, add dependencies, or change synchronization protocols.

## Dependencies

None. The existing image importer and pending-attachment path accept the captured File. Native camera availability remains browser- and Device-dependent.

## Acceptance checks

- [ ] The image control exposes distinct Take photo and Add image actions.
- [ ] Take photo uses an image-only single-file input with the rear-camera capture hint and captures at most one image per action.
- [ ] A captured File receives the same resize, compression, size validation, preview, caption, persistence, and history behavior as a selected File.
- [ ] The configured image maximum is enforced without silently replacing an existing Attachment.
- [ ] Cancelling capture leaves photos, notes, occurrence time, and other draft values unchanged; Add image remains usable when capture is unsupported or unwanted.
- [ ] The production-build offline Playwright workflow verifies the browser capture contract and injects an image through the camera input, then proves preview, caption, save, and offline reload through public UI behavior.
- [ ] At least one physical mobile Device manually qualifies native camera launch, rear-camera behavior where offered, cancellation, offline capture, and reopen; its browser and OS are recorded with the result.
- [ ] Existing attachment synchronization regression checks pass, and no untested browser or Device camera support is claimed.

## Current evidence and qualification limits

The current image control offers only file selection. The existing attachment pipeline already converts and stores browser Files offline and synchronizes their content separately from SQL references. Chromium file-input automation cannot prove native camera launch. No physical Device camera qualification has been performed.
