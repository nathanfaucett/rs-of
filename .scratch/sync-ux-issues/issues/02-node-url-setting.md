# 02: Settable sign-in Node URL

**Status:** ready-for-agent
**Work status:** resolved

**Blocked by:** None

"Node is unavailable or returned an invalid setup descriptor." is useless when the user cannot set the URL. The sign-in Node URL becomes a user setting on the Settings page while the profile is signed out. Save accepts an https origin, or an http origin on loopback only, with no credentials or path. The user can reset to the default. The form is disabled while signed in.

## Acceptance

- [x] A signed-out user can set, save, and reset the Node URL.
- [x] An invalid value is rejected with a clear message and nothing is saved.
- [x] The form is disabled while signed in.

## Comments

Resolved. `apps/logger/src/lib/auth/node-origin.ts` holds `normalizeNodeOrigin`, `loadNodeOrigin`, `saveNodeOrigin`, and `clearNodeOrigin` over the `logger:node-origin` localStorage key; an invalid stored value is dropped. `application.svelte.ts` exposes `nodeOrigin`, `nodeOriginOverridden`, `setNodeOrigin`, and `resetNodeOrigin`; both reset `sdkPromise` and `startup`, and both refuse while authenticated. The Settings page renders the form above the Sign In button.

Verified by `node-origin.test.ts`, `application.test.ts`, and the Logger devices suite.
