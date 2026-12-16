Status: ready-for-agent

# Logger and shared sync setup UX

## Outcome

The sync setup screens must tell the user what each channel does, accept the values the user can actually correct, and check each value before the app trusts it. Every failure must name the setting that failed and the next action.

## Sync status

Each synchronization channel shows its own icon and idle text. Two channels exist: direct device sync (a p2p icon) and signed-in Cloud backup (a cloud icon). The File sync channel is removed. File content is delivered by the same direct Room exchange as records, so it has no separate state to report.

## Node URL

The sign-in Node URL is a user setting while the browser profile is signed out. Save accepts only an https origin, or an http origin on loopback, without credentials or a path. The user can reset to the default from the same form. The form is the answer to "Node is unavailable or returned an invalid setup descriptor.": the user can now point at a different Node.

## Signaling URL

The signaling field holds the server base URL only. The client package appends the well-known WebSocket path (`/v1/ws`). A path, query, or fragment in the field is an error. Optional username and password are separate fields; the app composes them into the stored URL and percent-encodes the values. Save probes the server with a one-off Room join first. A failed probe reports the reason and saves nothing. A stored full endpoint is split into base URL and credentials on load and rewritten on save.

## Node health checkpoint

A Node URL is accepted only after `/idp/health` and `/storage/health` both answer ok with the app origin allowed. The error names the failed paths and the checks the user should make. Cloud backup and sign-in use the same checked origin.

## Notifications

Notification toasts use the same solid card background and text colors as inline alerts. A toast is readable on every page background.

## Validation seams

- Focused unit tests for URL parsing, composition, and health checks.
- Real browser profiles for the Logger and password-manager device suites, including pairing, exchange, and failed-URL states.
- The signaling client probes a real signaling server in the SDK browser tests.

## Acceptance

- The sync status shows one distinct icon per channel; no file channel exists.
- A signed-out user can set, save, and reset the Node URL; a bad value is rejected with a clear message and nothing is saved.
- A signaling URL with a path is rejected; username and password are accepted and probed before save; a stored full endpoint is rewritten to a base URL.
- A Node URL is saved only after both health endpoints answer.
- Notification toasts are readable.
