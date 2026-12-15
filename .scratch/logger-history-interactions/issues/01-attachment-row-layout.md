# 01: Fix the Attachment row overflow in the Entry editor

**What to build:** an imported image can be removed while editing an Entry on a phone. On a 390 px-wide viewport the existing Attachment preview row renders its remove control outside the row's box, so the button cannot be reached. The row must keep the thumbnail, the metadata, and the remove action all inside its own bounds on every supported viewport. This is a layout fix; attachment behavior itself does not change.

**Blocked by:** None (can start immediately)

**Status:** ready-for-agent

- [ ] The thumbnail has a fixed square box with cover cropping, so a wide or portrait image cannot claim the row's full width.
- [ ] The metadata column (media type, size, dimensions, caption) shrinks instead of pushing the remove control out of the row.
- [ ] The remove button's rendered box stays inside the Attachment row's box at 390 px width, verified by comparing the two rects in a real mobile browser.
- [ ] Adding, previewing, and removing an Attachment still works on desktop and on mobile.
- [ ] No behavior change for import limits, captions, or pending-image drafts.
