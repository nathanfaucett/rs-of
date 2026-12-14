# Meals daily photo history and camera capture

Status: ready-for-agent

Work status: open

Advances [M4](../../docs/goal.md) additional client support.

## Problem Statement

A User recording meals needs a daily visual history, a simple one-photo Entry, and a way to capture a meal at the moment it happens. Logger currently groups Meals Entries by day but renders a separate card for every Entry, so the day does not read as one visual unit. A new Meals Entry requires a photo but permits four, which adds unnecessary choice for the intended workflow. The image control only opens file selection and does not explicitly offer device camera capture.

The grouping calculation is not the problem: it already uses Entry occurrence instants in the Log time zone. The missing behavior is the presentation boundary around each day, the Meals Template default, and the camera entry point into the existing attachment workflow.

## Solution

Logger will present each day-grouped history day as one card containing all of that day's Entries, photos, notes, Summaries, and existing actions. Meals will inherit this shared behavior without introducing a persisted Template identity. Other grouping modes will retain their current presentation.

A new Meals Log will require exactly one photo per Entry. This changes only the default copied into new Meals Logs; existing Logs and other Templates keep their configuration.

The image control will offer **Take photo** beside **Add image**. On supported mobile devices, Take photo opens the native camera with a rear-camera hint. The captured image enters the same preview, caption, compression, offline persistence, and synchronization path as a selected image. Add image remains available when camera capture is unsupported or unwanted.

## User Stories

1. As a User, I want all meals from one day in one card, so that I can review that day as a whole.
2. As a User, I want meals from different days in separate cards, so that the daily boundaries are clear.
3. As a User, I want newer days shown before older days, so that my current history is easy to reach.
4. As a User, I want each meal's photo, note, caption, and occurrence time inside its day card, so that I retain the context for every meal.
5. As a User, I want same-day Summaries inside the day card, so that my observations stay with the meals they describe.
6. As a User, I want Edit and Delete actions for each Entry inside a day card, so that aggregation does not remove existing control over my records.
7. As a User, I want Entries with identical occurrence times to remain separately visible, so that no meal disappears from the presentation.
8. As a User, I want day assignment to use the Entry occurrence time in the Log time zone, so that changing or correcting a photo does not move it to the wrong day.
9. As a User, I want week, month, and ungrouped history behavior to remain unchanged, so that the daily presentation improvement does not disrupt other views.
10. As a User creating a Meals Log, I want exactly one required photo per Entry, so that the recording workflow stays simple and consistent.
11. As a User, I want the image control to show the one-photo limit, so that I understand what the Entry expects before I save.
12. As a User, I want a clear rejection when I try to add a second photo, so that the first photo is not replaced without my consent.
13. As a User with an existing Log, I want its configured image limits retained, so that a Template default change does not rewrite my settings or history.
14. As a mobile User, I want a Take photo action, so that I can record a meal without first saving a picture through another app.
15. As a mobile User, I want the rear camera requested when available, so that I can photograph a meal conveniently.
16. As a User, I want to preview and caption a captured photo before saving, so that I can check and describe the attachment.
17. As a User, I want a captured photo resized and compressed like a selected photo, so that both sources obey the same storage limits.
18. As a User, I want to capture and save a photo while offline and reopen it later, so that camera use does not weaken offline-first behavior.
19. As a User, I want cancelling camera capture to leave my draft unchanged, so that I do not lose notes or other entered values.
20. As a User, I want Add image to remain available, so that I can choose an existing picture or continue on a device without supported camera capture.
21. As a User with synchronized Devices, I want captured photos to use the existing attachment synchronization path, so that their transport behavior matches selected photos.

## Implementation Decisions

- Change the shared day-grouped history presentation from one card per Entry to one card per day. Keep each Entry as a distinct region inside its day card.
- Apply the day-card behavior to every day-grouped Log. Do not infer a Template from the editable Log name and do not add a persisted Template ID for this presentation decision.
- Reuse the existing history grouping calculation. Continue to derive day membership from Entry and Summary occurrence instants in the Log time zone, with no generated group identity stored in records.
- Preserve newest-first day and Entry ordering, equal-timestamp visibility, Summaries, archived-field values, image captions, pending-image messages, and Entry actions.
- Leave week, month, and ungrouped presentation behavior unchanged.
- Set the Meals Template image minimum and maximum to one. Keep the field required.
- Instantiate new Meals Logs with the new default without modifying existing Log configuration, historical Entry values, attachment metadata, or other Templates.
- Add a separate camera file input and a Take photo action to the shared image input. Request image content and use the rear-camera capture hint. Capture one image at a time.
- Keep Add image and the existing selected-file path. Camera cancellation produces no attachment and leaves the rest of the Entry draft intact.
- Route captured and selected files through the same attachment preparation, count validation, preview, caption, compression, content write, and SQL reference workflow.
- Enforce the configured image maximum without silently replacing an existing attachment. The User removes the current image before adding another when the maximum is one.
- Add no dependency, schema change, public API change, wire-protocol change, migration, or new synchronization behavior for this work.
- Treat native camera capture as the supported mobile path. Do not build a custom desktop webcam interface in this feature.

## Testing Decisions

- Use the existing production-build Logger offline Playwright workflow as the only new automated test seam. This seam covers Template creation, Entry input, attachment preparation, history presentation, local persistence, and offline reload through public UI behavior.
- Test external behavior through accessible controls, visible content, day regions, attachment counts, validation messages, and reload results. Do not couple tests to component instance state, private functions, SQL rows, or File System internals.
- For day cards, create Entries and a Summary on two wall dates, include equal occurrence timestamps, verify one accessible card per day and all associated content and actions, and reload offline.
- For the Meals default, verify that a new Meals Log rejects an empty required photo, accepts one photo, rejects a second without replacing the first, displays the one-photo limit, and retains the saved photo after offline reload.
- For camera capture, verify the Take photo action and its browser capture contract, inject an image through that input, and prove the same preview, caption, save, and offline reload outcome as file selection. This automation does not claim to launch a native camera.
- Qualify native camera launch and capture manually on at least one physical mobile Device, recording its browser and OS. Check rear-camera behavior where offered, cancellation, capture while offline, and reopen. Do not claim support for untested browsers or Devices.
- Use the existing mixed-Template history and attachment synchronization workflows as regression checks where their shared behavior is touched. Add no lower-level unit or component test seam.
- Prior art is the existing Meals offline workflow, mixed-Template history workflow, and record/image synchronization workflow.

## Out of Scope

- Merging Entries, Summaries, or Attachment records into daily database records.
- Changing the history grouping algorithm or the presentation of week, month, and ungrouped history.
- Persisting a Template ID or introducing a Template-specific history layout setting.
- Changing existing Log image limits, historical Entries, Diary, Walks, Kick Counts, or Bowel Movements.
- A custom in-browser camera, desktop webcam support, video capture, burst capture, photo editing, or gallery management.
- New image formats, attachment limits, synchronization protocols, encryption, or Storage authorization behavior.
- Native application packaging or closed-browser camera behavior.
- Claiming physical camera support from Chromium file-input automation alone.

## Further Notes

The current implementation already groups history correctly by occurrence instant and Log time zone. The visual mismatch comes from the card boundary inside the Entry loop. The current Meals Template requires one image and allows four; new custom image fields already default to a maximum of one. The existing attachment importer accepts a browser File and performs bounded image conversion, so camera capture needs a new input path rather than a new storage design.

No implementation or runtime qualification was performed during the review. Current automated browser evidence is Chromium-based; native mobile camera behavior remains unqualified until the manual Device check is completed.

## Comments

- The three-ticket breakdown was approved. All tickets are independent and can start immediately.

- All three tickets are implemented on the `logger-meals-photo-history` integration branch: `apps/logger/src/routes/(app)/logs/[id]/+page.svelte` renders one card per day-grouped day, `apps/logger/src/lib/domain/templates.ts` sets the new Meals photo default to one, and `apps/logger/src/lib/ui/ImageInput.svelte` adds the camera input and the Take photo action. The production-build offline Playwright workflow passes in Chromium. Native mobile camera launch, rear-camera behavior, cancellation, offline capture, and reopen still need one manual check on a physical Device; the browser automation does not claim it.
