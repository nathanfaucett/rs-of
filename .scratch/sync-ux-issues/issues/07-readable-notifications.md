# 07: Readable notification toasts

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

Notification toasts render with a transparent background and unreadable text on dark page backgrounds. Every toast tone uses the same solid card background and solid text colors as the inline alerts. Toasts keep a shadow and stay above the page.

## Acceptance

- [x] Every alert tone has a solid background and solid text.
- [x] Toasts auto-dismiss after 5 seconds and can be dismissed by hand.

## Comments

Resolved. `packages/ui/src/lib/alert-variants.ts` gives every tone `bg-card` plus a solid text color, and `Notifications.svelte` adds `shadow-lg` to the toast wrapper. Auto-dismiss is the store default (`deleteAfterMS = 5000`) in `@ofsdk/svelte-headless`.

Verified visually on a fresh preview build: the sign-in warning, the Node URL errors, and the two signaling errors all render readable toasts.
