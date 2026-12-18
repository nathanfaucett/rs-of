# @ofsdk/ui

Shared UI components, design tokens, and base styles for the @ofsdk applications.

## Components

Presentational (styled markup over the shared tokens):

- **Alert** — Info, success, warning, danger tones with appropriate ARIA roles
- **Notification** / **Notifications** — Toast notifications; `Notifications` renders a fixed top-center stack from any store shaped like `createNotifications()` from `@ofsdk/svelte-headless`
- **Card** — Titled content sections with default, subtle, and danger tones
- **Page** — Page container with wide (72rem) and narrow (34rem) width variants
- **PageHeader** — Page title, optional description, and action area

Composite (application workflows with one shared implementation):

- **DeviceSettings** — Direct device setup: a Room you create or join with a 12-word code, the Room ID, icon statuses with short titles, signaling base URL with optional credentials, invitation pairing where only the announcing device approves, manual key approval, device labels, Room presence, and automatic connection state. Saving the signaling URL checks the server first — the Room join is probed before the URL is trusted, and pairing probes it again before it opens a Room. The URL is stored without its WebSocket path; the client package appends it. Direct device sync is never disabled by sign-in state. Apps provide the Room binding, sync status, and direct session. There is no sync button: the application session exchanges data on its own. `unifiedSignalingUrl(origin)` suggests the Unified endpoint for a configured Node origin and suggests nothing when the build configures none. `deviceSettingsCopy` holds the one copy every app shows, so the device-to-device setup reads the same everywhere. `splitSignalingUrl`/`composeSignalingUrl` split a stored URL into base URL and credentials for the form and recompose it on save.

Interactive (built on [@ui-sdk/svelte](https://www.npmjs.com/package/@ui-sdk/svelte) primitives, so keyboard, focus, and ARIA behavior come from the SDK):

- **Button** — `variant` (primary, secondary, ghost, danger, warning), `size` (sm, md, lg, icon), `type` (including `submit`), async `onclick` pending state, `bind:element` for focus management
- **Checkbox** / **CheckboxGroup** — `bind:checked` / `bind:value` for single and grouped checkboxes
- **Dialog** — Modal dialog with `bind:this` + `.show()` / `.close()`
- **Field** — Label, description, validation issues, and required marker on the SDK field primitive (the control's `id`, `aria-labelledby`, `aria-describedby`, and `aria-invalid` are wired by the SDK)
- **Input** / **Textarea** / **Select** — Form controls with `bind:value`, `disabled`, `readOnly`, `required`
- **Label** — Standalone label

## Styling

- **Design tokens** (`tokens.css`) — Light/dark color palette, spacing, radii as CSS custom properties with Tailwind v4 `@theme inline` mapping
- **Base styles** (`base.css`) — Element-tag rules are limited to what has no primitive: box reset, `html`/`body` viewport, `html.extension*` popup sizing, scrollbars, typography, and `:focus-visible`. All component styling lives in `@layer components` classes (`.btn*`, `.input`, `.textarea`, `.select`, `.checkbox`, `.field*`, `.table` incl. responsive stacking, `.value`) consumed by the components above. Applications should not add their own CSS files or `<style>` blocks; app-specific layout belongs in Tailwind utility classes in the markup.

## Utilities

- `cn(...inputs)` — Minimal class-merge helper (no external dependency)
- `UiSdk` — Re-export of `@ui-sdk/svelte` for future headless primitives

## Usage

```ts
import {
  Alert,
  Button,
  Card,
  Notifications,
  Checkbox,
  Dialog,
  Field,
  Input,
  Page,
  PageHeader,
  Select,
  Textarea,
  cn,
} from "@ofsdk/ui";
import "@ofsdk/ui/tokens.css";
import "@ofsdk/ui/base.css";
```

## UI SDK Integration

This package builds interactive components on **shadcn's UI SDK** (`@ui-sdk/core` + `@ui-sdk/svelte`):

- **Button, Checkbox, CheckboxGroup, Dialog, Field, Input, Label, Select, Textarea** all wrap SDK primitives and style them with the shared tokens
- New interactive components must use SDK primitives rather than hand-rolled ARIA wiring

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

Apps import the built `dist/` output, not `src/`. Run `pnpm packages:prepare` from the repository root (or use any root `dev`/`build` script) after you change `src/`, so consumers see the new exports.

## Related

- [@ofsdk/svelte-headless](../svelte-headless) — Headless state utilities (offline, theme, storage, etc.)
- [Project goals](../../docs/goal.md)
