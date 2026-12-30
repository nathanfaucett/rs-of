# 03: Make shared controls accessible in all three apps

Status: ready-for-agent

Blocked by: None (can start immediately)

Spec: [Shared app experience](../spec.md)

## What to build

Fix navigation, fields, and dialogs in the existing design system. Verify the fixes through app flows rather than making a second app shell or a new set of controls.

## Acceptance checks

- [ ] Expanded, collapsed, and mobile navigation retain named controls, visible focus, and active-page indication. Each rendered frame has one skip link to the main landmark.
- [ ] Shared fields honor supplied IDs and associate labels, help, and errors with single controls and groups. Failed custom validation focuses the first invalid control or group. Verify with Logger's grouped fields and representative forms in Password Manager and Management.
- [ ] Long dialogs fit a short viewport, including on touch screens. The body scrolls, actions stay reachable, and focus returns on close. Changed feedback honors reduced motion and uses semantic colors in light and dark themes.
- [ ] Browser checks exercise the shared behavior in all three apps. Keep app-specific accents, breakpoints, navigation, and domain actions.
