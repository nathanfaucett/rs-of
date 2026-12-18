Status: needs-triage
Work status: resolved — implemented on branch `better-sync-ux`

# Sync setup review

## User outcome

A person runs the browser applications against the published runtime images and
the sync setup is honest: a build that names no Node suggests no signaling URL,
a signaling server that does not answer is reported instead of a permanent
"Connecting…", and two compose examples show both deployment paths in Docker.

## Scope

- The signaling URL the applications suggest, and the failure surface for a
  signaling server that does not answer.
- Two Docker Compose examples for the runtime images: the independent services
  with their shared ofdb SQL servers, and one unified Node.
- The unified Node must not record where a browser application is served.

## Non-goals

- TLS termination in the compose examples. Deployments put their own proxy in
  front of the images.
- The owner setup ceremony for the independent services, which keeps its own
  documented flow in `config/README.md`.
- New browser suites beyond the signaling failure case.

## Dependencies

- `Dockerfile.server` builds the ofdb SQL server image the independent services
  share. No published image changes.
- A Chromium browser for the package browser suites.

## Current evidence or qualification limits

- `cargo test -p unified-server --features test-fixtures --test composition`
  passes serially (9 tests). Run serially: parallel workers push the seeded
  server startup past its three-second budget.
- The `--features test-fixtures` build of `unified-server` did not compile on
  the parent commit (duplicate `Ipv4Addr` import in `src/cli.rs`); the duplicate
  is removed here so the seeded path compiles and can be tested.
- The browser application suites that drive the real Node need a local Portless
  proxy on port 1355 and did not run in this worktree.
