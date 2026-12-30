# 02. Match sites and generate passwords in Rust

Status: ready-for-agent

Blocked by: [01](01-product-scope-and-threat-model.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Web and extension Users get the same login matches and generated passwords from a new Rust crate, `vault-core`, through WASM.

## Acceptance checks

- [ ] `vault-core` follows the `no_std` default and does no I/O. Callers supply rows, time, and randomness.
- [ ] It builds for Linux, macOS, Windows, Android, iOS, and `wasm32-unknown-unknown`.
- [ ] Existing match and generator test cases become shared fixtures. Native and WASM builds pass them.
- [ ] The web generator, extension suggestions, badge, and fill use the crate. The replaced TypeScript is deleted.
- [ ] Malformed URLs and rules return an error or no match. Fuzz tests find no panic.
- [ ] The build and CI make the WASM package from this checkout.

## Scope and non-goals

Establishes the crate and its browser binding. Non-goals: cryptography and storage.

## Current evidence

URL matching and generation exist only in TypeScript.
