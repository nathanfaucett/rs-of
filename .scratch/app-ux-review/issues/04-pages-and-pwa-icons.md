Status: needs-triage
Work status: resolved — implemented and merged to main in 71f89fee

# 04 Pages index actions and PWA splash icons

## User outcome

Each application card puts **Open web app** beside the title and the downloads at
the bottom of the card, and the PWA launch screen shows the app mark without a
solid block behind it.

## Implementation

- `apps/pages/src/routes/+page.svelte`: only the open action stays in the card
  header snippet; the downloads move to a bottom row.
- `apps/{logger,management,password-manager}/static/*.png` are re-rendered with
  a transparent background and the brand-colored mark, and each manifest
  `background_color` becomes `transparent`.

## Acceptance checks

- `pnpm --filter @ofsdk/pages check`, `run test`, `run lint`.
- Each app build still references its icons (`pnpm --filter "./apps/*" run build`
  covers the manifest wiring).

## Current evidence or qualification limits

- Splash appearance is an OS rendering detail; this change removes the solid
  background from the icon and the manifest rather than asserting pixels.
