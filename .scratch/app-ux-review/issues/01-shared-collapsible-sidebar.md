Status: needs-triage
Work status: resolved — implemented and merged to main in 71f89fee

# 01 Shared collapsible sidebar

## User outcome

Every application shows one sidebar that a person can collapse to an icon rail,
and the collapse state stays on the next visit.

## Implementation

- New `packages/ui/src/lib/Sidebar.svelte` (`Sidebar`, `SidebarItem`) with
  `items`, `brand`, `railActions`, `railSection`, `footer`, `headerActions`,
  `mobileNav`, `collapsedKey`, and `breakpoint`.
- Logger `AppShell.svelte`, Management `(auth)/+layout.svelte`, and Password
  Manager `NavSidebar.svelte` use it. The orphaned `FilterSidebarItem.svelte`
  is deleted.

## Acceptance checks

- `packages/ui` and the three apps pass `check` and `lint`.
- `pnpm --filter @ofsdk/logger test:devices` and
  `pnpm --filter @ofsdk/password-manager test:devices` pass with the new rail.

## Current evidence or qualification limits

- Collapse state uses `localStorage` per application key.
