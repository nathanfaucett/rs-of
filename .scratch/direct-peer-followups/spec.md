# Direct peer follow-ups: test relocation, package docs, and SDK-level peer store and sessions

Status: ready-for-agent

Work status: resolved

Related specs: [Peer Signaling Server](../peer-signaling/spec.md), [Direct Peer SDK and device settings](../direct-peer-sdk/spec.md)

## Problem Statement

The direct peer work shipped, but its follow-up review found three problems:

1. The new browser test suites live in the repository's Rust test root instead of next to the packages they test. Nothing in the workspace or CI runs them, they borrow another package's test server by raw relative path, and the only reference to them is one documentation link. A contributor cannot discover or run them the way every other package browser test runs.
2. The new private signaling client package is missing from the package tables, so the package map no longer matches the workspace.
3. Password Manager now carries hundreds of lines of logic that are platform concerns, not application concerns: local peer persistence, device identity storage, cross-tab revocation fan-out, room reconnection, per-peer attempt management, and direct-sync orchestration. The application should compose std-like packages and bind them to Svelte, not re-implement the peer runtime in every app.

## Solution

Move the browser suites into the packages they test, following the existing package browser-test convention so the workspace test runner picks them up. Complete the package map. Then lift the peer runtime out of Password Manager into the application SDK: one browser peer store (identity, approvals persistence, revocation fan-out, settings) and one direct-sync session manager (room lifecycle, wakeups, per-peer attempts, transport handoff). Applications keep only what is genuinely theirs: consent, labels, vault binding policy, and Svelte bindings.

## User Stories

1. As a contributor, I want every package browser suite to live next to its package, so that I can find and run it with the same commands I already use.
2. As a contributor, I want the workspace test runner to execute the direct peer suites, so that they cannot silently rot outside any test entry point.
3. As a contributor, I want the package map to list every workspace package, so that I can see what exists and whether it is publishable.
4. As an app developer, I want a ready browser peer store from the SDK, so that I do not write IndexedDB persistence, identity storage, and revocation fan-out myself.
5. As an app developer, I want approvals, identity, and settings loaded for me from origin-local storage, so that my app works correctly across tabs and restarts without custom glue.
6. As an app developer, I want a direct-sync session manager from the SDK, so that I do not manage room reconnection, backoff, wakeups, or per-peer attempts in app code.
7. As an app developer, I want to supply the sync scope and receive the transport in a callback, so that the SDK never selects or opens a store.
8. As an app developer, I want room access to flow through the SDK, so that my app does not depend on the signaling client directly.
9. As a Password Manager User, I want the same device settings and direct vault sync behavior after the refactor, so that nothing about pairing, approval, removal, or sync changes under me.
10. As a Password Manager User, I want removals to stop live tabs immediately, so that revocation stays immediate regardless of which layer owns persistence.
11. As a Password Manager maintainer, I want vault binding policy, validation, labels, and QR UI to stay in the app, so that application consent rules remain application code.
12. As a maintainer, I want the SDK transport documentation to reference the suites' new home, so that instructions do not point at deleted paths.
13. As a maintainer, I want the direct-peer specs' boundary rules preserved, so that data packages still never depend on peer discovery and transports stay structural for owners.

## Implementation Decisions

### Test relocation

- The SDK peer browser suite moves into the SDK package's own browser-tests directory, with a package-level Playwright config and a `test:browser` script, following the SQL and KV package convention. The workspace test runner then executes it through the package script.
- The owners composition suite stays one suite and moves next to the SDK package as well: it tests SDK-to-owner composition (SQL direct replica, KV sync transport, File System metadata and file-session interfaces over one approved transport), not any single owner.
- Both suites reuse the existing static test server used by package browser tests instead of adding a second server; the reference goes through a package-aware path, not a raw relative escape hatch.
- Delete the top-level directories. Update the SDK transport documentation and every README command that referenced the old locations. The suites' behavior and coverage do not change.

### Package map

- Add the signaling client to both the publishable and private tables as appropriate: it is a private workspace package with no dependencies.

### SDK browser peer store

- The application SDK gains a browser peer store that returns a device identity, a persistent approvals list, and device settings (signaling URL and Room ID) backed by origin-local storage. The identity is a nonextractable Ed25519 signing key created once per origin; simultaneous first launches converge on one key.
- Removals fan out to live tabs immediately through an origin-local broadcast channel, even when the durable write fails; a failed write fails closed for that key in the current runtime and asks for a retry, matching the existing approval semantics.
- The store exposes watch functions for approvals and settings and shares one instance between Settings UI and the sync coordinator.
- Applications keep: user-assigned labels, consent and fingerprint confirmation, vault binding policy, and validation.

### SDK direct-sync session

- The application SDK gains a direct-sync session manager. The app starts it with a signaling URL, Room ID, transport scope, and an owner callback that receives each opened transport. The manager owns room join and reconnect with backoff, online-event wakeups, one attempt per approved peer at a time, listener-versus-opener role choice by public-key order, cancelation of obsolete opens, and a status surface the app can render.
- The manager never selects a store, derives a scope from Room membership, or interprets history. The owner callback hands each transport to the existing SQL replica workflow (or another owner interface).
- Room joining moves behind the SDK; the application no longer imports the signaling client directly.
- Direct sync and signed-in Storage stay separate modes with no fallback or automatic rebinding; the application coordinator decides which mode attaches, as today.

### Boundaries preserved

- Data packages still must not depend on peer discovery or identity. The peer store and session manager live in the application SDK; owners keep receiving transports structurally.
- The signaling client keeps zero dependencies and its existing public interface.

## Testing Decisions

- Test external behavior only: the public SDK interface, the relocated suites' observable outcomes, and the application's user-visible workflow. Do not test private module layout.
- Relocation: each suite must pass through its package script, and the workspace test runner must include it exactly once — verify the old location is gone and the documentation commands work from a clean checkout. Prior art: the SQL and KV package browser tests and their configs.
- Peer store: SDK-level tests cover identity reuse across reopen, duplicate-safe add/remove, persistence-failure fail-closed behavior, and cross-tab revocation fan-out. Prior art: the existing approvals unit tests.
- Session manager: SDK-level browser tests with real DataChannels and the real signaling server cover reconnect after room loss, online wakeups, one-attempt-per-peer, cancelation, and transport handoff to an owner. Prior art: the relocated SDK peer suite and the owners composition suite.
- Behavior preservation: the existing Password Manager devices acceptance (pairing, locked-vault restore, offline merge, mode isolation, removal) must pass unchanged after the glue move; it is the highest seam and needs no new scenarios.
- Qualification status: CI runs the SQL, KV, and SDK package browser suites in the `browser-tests` job through `pnpm test:browser`. The Password Manager sync and devices workflows stay manual local evidence.

## Out of Scope

- CI wiring for the Password Manager sync and devices workflows; those need a Portless HTTPS proxy and a full local Node, so they stay local evidence.
- The signed-in Storage regression was re-run after the relocation; see the direct-peer SDK spec comments.
- Changes to the signaling wire protocol, service limits, or the direct peer transport protocol.
- New transports, native or browser-to-native WebRTC, TURN, WAN, or package publication.
- Changing vault formats, backup/import, or Installation-based sync contracts.

## Further Notes

- The relocation is behavior-preserving; the glue move must also be behavior-preserving for the Password Manager user. Both land under the [Direct Peer SDK](../direct-peer-sdk/spec.md) acceptance rules, including its documented exception.
- The README claims about local Chromium coverage keep their meaning: they describe manual local evidence, not CI-recorded results.
