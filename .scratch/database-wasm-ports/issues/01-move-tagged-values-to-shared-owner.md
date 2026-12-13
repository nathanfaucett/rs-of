# 01: Move tagged values to the shared value owner

**What to build:** SQL, KV, CLI, and tests use one lossless tagged value codec owned by `ofdb-value`. Application values keep their exact representation and behavior, while SQL no longer depends on the KV facade for serialization. This prefactor makes the later SQL port split independent of the KV port.

**Blocked by:** None (can start immediately).

**Status:** ready-for-agent

## Scope and non-goals

Move the existing tagged `Value` and `JsonValue` JSON codec and its tests to the shared value owner. Update all current consumers and remove the old KV re-exports in the same complete change. Do not split the combined WASM port, redesign either TypeScript value interface, change SQL CLI shorthand, or add compatibility aliases.

## Dependencies

None. The combined database WASM port remains in place and consumes the shared codec until tickets 02 and 03 replace it.

## Acceptance checks

- [ ] `ofdb-value` exposes the canonical tagged codec for every existing `Value` and `JsonValue` kind.
- [ ] SQL, KV, CLI, browser bindings, and tests use the shared owner; the old KV codec exports and duplicate implementation are gone.
- [ ] Public codec tests prove lossless round trips for null, type, UUID, boolean, signed and nested integers, all float bit patterns, text, blobs, arrays, and objects.
- [ ] Malformed tags, unknown fields, invalid payloads, overflow, and invalid base64 or UUID input retain their rejection behavior.
- [ ] Text that resembles base64 remains text under the tagged contract; nested numeric precision and object keys are preserved.
- [ ] Existing SQL and KV facade tests pass, and the SQL real-browser value tests prove no change at the TypeScript seam.
- [ ] SQL and KV persisted formats and history protocol versions 7 and 3 are unchanged; no migration or compatibility path is introduced.
- [ ] Focused Rust formatting, Clippy, and relevant documentation updates are complete.

## Current evidence and qualification limits

The current combined SQL binding imports the codec from `ofdb-kv`, while both facades already depend on `ofdb-value`. The preceding review did not run baseline builds or tests. This ticket qualifies codec behavior and current consumers only; it does not qualify independent SQL or KV browser artifacts.
