Status: needs-triage
Work status: resolved — implemented and merged to main in 71f89fee

# 05 Password Manager sync entry point and password generator

## User outcome

Sync is set up in one place, Settings, and a strong password can be generated
without an unlocked vault.

## Implementation

- `routes/+page.svelte` keeps only **Restore encrypted backup** and
  **Sync and device settings** on the vault selector; the sign-in and sign-out
  actions are only in Settings, where the Node URL form also lives
  (`lib/auth/node-origin.ts`, `lib/auth/node-health.ts`, settings page).
- `lib/devices/DeviceSettings.svelte` takes the Node origin from
  `application.nodeOrigin`, so the signaling default follows the Node URL.
- `lib/vault/secrets/generate-password.ts` draws from `crypto.getRandomValues`
  with rejection sampling and includes one character from each chosen set.
- `routes/(app)/generate/+page.svelte` is a new nav destination in
  `layout/NavSidebar.svelte`.

## Acceptance checks

- `pnpm --filter @ofsdk/password-manager test` (unit, includes the generator).
- `pnpm --filter @ofsdk/password-manager test:devices` and `test:offline`.
- `run check` and `run lint`.

## Current evidence or qualification limits

- The generator destination is new code with no storage or sync surface.
