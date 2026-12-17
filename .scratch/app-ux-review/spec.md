Status: needs-triage
Work status: resolved — implemented and merged to main in 71f89fee

# Application UX review fixes

## User outcome

The four browser applications (`apps/pages`, `apps/management`, `apps/logger`,
`apps/password-manager`) present each action on the page where it belongs, share
one collapsible sidebar, and let a person point each application at its Sync
Server without fighting a wrong default or a blocked browser request.

## Scope

- GitHub Pages index button placement.
- Management service addresses as inputs plus one Node origin that fills them,
  and Settings as a modal.
- One shared collapsible sidebar component in `packages/ui` used by every app.
- Logger: Node URL health check on load with a notification, sync-chain reset,
  image captions from notes, a late-night meal slot, no empty notes block, and a
  direct delete action per entry.
- Password Manager: the same Node URL setup as Logger, one sync entry point, and
  a generate-password destination that works while the vault is locked.
- The local Unified Node allows each local browser application origin by
  default, so cross-origin Node calls from Logger are not blocked.
- PWA icons and the splash background carry no solid color.

## Non-goals

- New password-manager features beyond the generator destination.
- Separate-service discovery flows for Management.
- Changing the IdP, Storage, or Service HTTP contracts.

## Acceptance checks

- `pnpm --filter "./apps/*" --filter @ofsdk/ui run check`, `run lint`, and `run test`.
- `cargo test -p unified-server --all-features` (the two composition budget
  failures in this environment are pre-existing; each passes alone).
- Affected package browser suites: `pnpm --filter @ofsdk/logger test:history`,
  `test:devices`; `pnpm --filter @ofsdk/password-manager test:devices`,
  `test:offline`.

## Dependencies

- `@ofsdk/ui` rebuilds before the apps (`pnpm packages:prepare`).
- A running Portless HTTPS proxy for the local browser suites.

## Current evidence or qualification limits

- The real-backend sync suites (`test:sync`) did not run here: the default
  `PORTLESS_PORT` of 1355 does not match the local proxy at 1357 in this
  worktree. The default browser-origin allowlist is covered by the extended
  preflight assertion in `services/unified-server/tests/composition.rs`.
- The logger `test:offline` suite has eight failures that also fail at the
  parent commit: `getByText` does not match a `title` attribute, and
  `locator("fieldset").first()` now names the sidebar sync status.
