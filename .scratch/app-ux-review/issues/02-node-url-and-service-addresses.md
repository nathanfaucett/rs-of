Status: needs-triage
Work status: resolved — implemented and merged to main in 71f89fee

# 02 Node URL, service addresses, and Settings as a modal

## User outcome

A person points each application at its Sync Server from Settings, the local
Node answers cross-origin health checks, and Management configures each service
address separately or from one Node origin.

## Implementation

- `services/unified-server/src/cli.rs`: `BROWSER_APPS` defaults the browser
  origin allowlist to Password Manager and Logger, so Logger Node calls are no
  longer blocked by CORS. `tests/composition.rs` asserts the preflight.
- Logger and Password Manager share the Node URL pattern
  (`node-origin.ts`, `node-health.ts`): check before save, the same check when
  the app restores sign-in on load with a notification, and reset to default.
- Management `ConfigForm.svelte`: per-service inputs with `/version` checks and
  one Node origin that fills them all. `SettingsDialog.svelte` plus
  `settingsDialog.svelte.ts` host Settings as a modal; the `/config` route only
  opens it.

## Acceptance checks

- `pnpm --filter "./apps/*" run check`, `run lint`, `run test`.
- `cargo test -p unified-server --all-features` (the two composition budget
  failures are pre-existing; each passes alone).

## Current evidence or qualification limits

- The real-backend sync suites did not run in this environment: the default
  `PORTLESS_PORT` of 1355 does not match the local proxy at 1357.
