# @ofsdk/ui

Shared UI components, design tokens, and base styles for the @ofsdk applications.

## Components

- **Alert** — Info, success, warning, danger tones with appropriate ARIA roles
- **Card** — Titled content sections with default, subtle, and danger tones
- **Field** — Form field with label, description, validation issues, and required marker (built on [@ui-sdk/svelte](https://www.npmjs.com/package/@ui-sdk/svelte) field primitive)
- **Page** — Page container with wide (72rem) and narrow (34rem) width variants
- **PageHeader** — Page title, optional description, and action area

## Styling

- **Design tokens** (`tokens.css`) — Light/dark color palette, spacing, radii as CSS custom properties with Tailwind v4 `@theme inline` mapping
- **Base styles** (`base.css`) — Typography, scrollbars, focus rings, form controls, button classes (`.btn`, `.btn-primary`, etc.), field classes, table classes, `.value` class
- **App-specific CSS** (extension popup sizing, select dropdown arrows, responsive tables) remains in each application

## Utilities

- `cn(...inputs)` — Minimal class-merge helper (no external dependency)

## Usage

```ts
import { Alert, Card, Field, Page, PageHeader, cn } from "@ofsdk/ui";
import "@ofsdk/ui/tokens.css";
import "@ofsdk/ui/base.css";
```

## UI SDK Integration

This package builds interactive components on **shadcn's UI SDK** (`@ui-sdk/core` + `@ui-sdk/svelte`):

- **Field** uses the SDK field primitive for accessible label/description/error association
- Future interactive components (Dialog, Select, Menu, etc.) will use SDK primitives

> **⚠️ Beta dependency**: The UI SDK is at `0.1.0-beta.24`. Its APIs may change; the dependency is pinned deliberately. Before building new components on it, read the SDK's shipped documentation:
>
> - `node_modules/@ui-sdk/svelte/docs/llms.txt` (overview)
> - `node_modules/@ui-sdk/svelte/docs/components/` (per-component docs)

## Development

```sh
# From repository root
pnpm --filter @ofsdk/ui run check   # Type-check
pnpm --filter @ofsdk/ui run lint    # Lint
pnpm --filter @ofsdk/ui run test    # Unit tests
pnpm --filter @ofsdk/ui run build   # Build + package (svelte-package + publint)
```

## Related

- [@ofsdk/svelte-headless](../svelte-headless) — Headless state utilities (offline, theme, storage, etc.)
- [Project goals](../../docs/goal.md)
