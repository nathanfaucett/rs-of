# 03: Take a photo with the device camera

**What to build:** A User can choose **Take photo** beside **Add image** in an image field. Supported mobile Devices open the native camera with a rear-camera hint. The captured image follows the existing preview, caption, compression, validation, offline save, history display, and synchronization path. Add image remains available as a fallback.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

Work status: resolved

## Scope and non-goals

Add a separate single-image camera input to the shared image control and route its File through the existing attachment workflow. Respect configured image maxima and disabled or busy states. Camera cancellation adds nothing and preserves the draft. Do not build a custom in-browser camera or desktop webcam interface, add video or burst capture, replace the attachment store, add dependencies, or change synchronization protocols.

## Dependencies

None. The existing image importer and pending-attachment path accept the captured File. Native camera availability remains browser- and Device-dependent.

## Acceptance checks

- [x] The image control exposes distinct Take photo and Add image actions.
- [x] Take photo uses an image-only single-file input with the rear-camera capture hint and captures at most one image per action.
- [x] A captured File receives the same resize, compression, size validation, preview, caption, persistence, and history behavior as a selected File.
- [x] The configured image maximum is enforced without silently replacing an existing Attachment.
- [x] Cancelling capture leaves photos, notes, occurrence time, and other draft values unchanged; Add image remains usable when capture is unsupported or unwanted.
- [x] The production-build offline Playwright workflow verifies the browser capture contract and injects an image through the camera input, then proves preview, caption, save, and offline reload through public UI behavior.
- [ ] At least one physical mobile Device manually qualifies native camera launch, rear-camera behavior where offered, cancellation, offline capture, and reopen; its browser and OS are recorded with the result.
- [ ] Existing attachment synchronization regression checks pass, and no untested browser or Device camera support is claimed.

## Current evidence and qualification limits

`apps/logger/src/lib/ui/ImageInput.svelte` now has a separate single-image camera input (`accept="image/*"`, `capture="environment"`) beside the existing multi-file input, and a **Take photo** action beside **Add image**. Both inputs feed the same `addFiles` path: attachment preparation, count check, preview, caption, compression, content write, and the SQL reference. Cancelling adds nothing and leaves the draft alone, and **Add image** still selects existing pictures.

Chromium automation proves the browser capture contract (attributes, one image per action), that a File injected through the camera input reaches the same preview, caption, save, history, and offline-reload outcome as a selected File, and that **Add image** still works afterwards. Chromium cannot launch a native camera, so native camera launch, rear-camera selection, cancellation, offline capture, and reopen still need one manual qualification on a physical mobile Device. No browser or Device camera support is claimed from this automation.
