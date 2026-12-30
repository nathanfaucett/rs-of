# 18. Prototype Rust WebRTC

Status: ready-for-agent

Blocked by: None (can start immediately)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

The maintainer gets a tested choice of Rust WebRTC library for native direct sync.

## Acceptance checks

- [ ] Each candidate opens an ordered data channel with Chromium in both directions and sends frames at the protocol limit with backpressure.
- [ ] Each candidate builds for Linux, macOS, Windows, Android, and iOS.
- [ ] The test includes STUN and TURN configuration.
- [ ] The result compares maintenance, license, binary size, memory, and reconnect behavior.
- [ ] The choice and the rejected options are recorded under `## Comments`. Prototype code is deleted.
- [ ] If no library passes, the ticket records this and work stops for a spec change.

## Scope and non-goals

Compare at least `webrtc` and `str0m`. This is a throwaway prototype.

## Current evidence

Linux WebKitGTK does not reliably supply WebRTC, so the webview cannot own this path.
