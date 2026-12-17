Status: needs-triage
Work status: resolved — merged to `main`

# 01 Let every browser origin use the Node API

## User outcome

A person opens a published application — for example the GitHub Pages build —
and it reads the local Node setup descriptor, posts the setup calls, and signs
in. No origin allowlist blocks the request.

## Implementation

- `services/unified-server/src/runtime.rs`: new `node_cors()` returns
  `CorsLayer::very_permissive().allow_private_network(true)`, the same policy the
  standalone IdP, Device, and Storage servers already use.
- `services/unified-server/src/node_setup.rs`: the Node reads, events, and
  writes routes all use `node_cors()`. The exact-origin allowlists and the
  `setup_origin_guard` middleware are deleted. The 403 "Browser origin not
  allowed" responses are removed from the contract annotations. The retained
  Node choice still binds the configured HTTPS origins.
- `services/unified-server/src/node_runtime.rs`: Create composition layers
  `node_cors()` on IdP, Management, Device, and Storage. The app-origin
  allowlist and the `apps` field of `NodeRuntime` are deleted.
- `services/unified-server/src/cli.rs`: the `setup --app-origin` help text now
  says the origins are recorded in the retained Node choice, not allowed for
  access.
- `openapi/node.json` regenerated.

## Scope and non-goals

- Scope: the unified Node HTTP API — `/setup/node`, `/setup/node/events`,
  `/setup/node/*`, and the composed `/idp`, `/management`, `/device`, `/storage`
  routes.
- Non-goals: the shared `services/setup` owner setup and `Join` hosts, the
  standalone `join-node` binary, and the seeded test fixture keep their own
  origin configuration. The protected Node code, OAuth tokens, and Authorization
  headers still decide access.

## Acceptance checks

- `cargo test -p unified-server --features independent-contracts --lib`
- `cargo clippy -p unified-server --all-features --all-targets`
- `cargo fmt --check` and the OpenAPI export check

## Dependencies

None.

## Current evidence or qualification limits

- The new `setup_routes_answer_any_browser_origin` test asserts that an
  unlisted origin reads `/setup/node` and passes the preflight with its method
  and headers mirrored.
- The browser suites that run the real Node (`apps/*/playwright.*.config.ts`)
  did not run in this environment: the local Portless proxy port does not match
  the requested 1355.
