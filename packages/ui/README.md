# @ofsdk/ui

Shared UI components, design tokens, and base styles for the @ofsdk applications.

Use the built workspace package from this checkout.

## Usage

Run `pnpm --filter @ofsdk/ui build` from the repository root. Render this in a Svelte workspace app to show a primary button. The button owns its component lifecycle.

```svelte
<script lang="ts">
  import { Button } from "@ofsdk/ui";
  import "@ofsdk/ui/tokens.css";
  import "@ofsdk/ui/base.css";
</script>

<Button variant="default">Continue</Button>
```

## Components

Presentational (styled markup over the shared tokens):

- **Alert** — Info, success, warning, danger tones with appropriate ARIA roles
- **Notification** / **Notifications** — Toast notifications; `Notifications` renders a fixed stack at the bottom of the window, above a mobile bottom bar, and adds scroll room to `#main-content` so that it does not trap a control. It accepts any store shaped like `createNotifications()` from `@ofsdk/svelte-headless`
- **Card** — Titled content sections with default, subtle, and danger tones
- **Page** — Page container with wide (72rem) and narrow (34rem) width variants
- **PageHeader** — Page title, optional description, and action area

Composite (application workflows with one shared implementation):

- **DeviceSettings** — Shared Room setup, invitation and key approval, and device status. Apps pass the `DeviceSync` from `@ofsdk/sdk` as `sync`. The default signaling server needs no setup. If the server does not answer, Advanced connection settings opens; **Use default server** removes a saved URL. An invitation supplies its own server. The form checks the signaling server before saving its base URL; the client adds the WebSocket path. Include the service mount path for Unified (`/signaling`), but not the WebSocket endpoint suffix. `unifiedSignalingUrl(origin)` returns the base URL of a configured Node, or an empty string.
- **SyncStatus** — In navigation, pass `href`: it shows one status in words that links to the sync settings. A problem in device or server sync is always shown. Without `href`, for Settings, it shows both channel labels and any app-supplied progress for records and images. A completed exchange does not confirm that every Device has the current data.
- **SigninCallback** — Shows sign-in progress, failure, and retry. Apps handle credentials and redirects. Only local-first apps supply a link back to local work.
- **SyncServerSettings** — Shared sign-in, sign-out, and Sync Server URL settings. Without a URL (`nodeOrigin` is undefined), it shows **Not connected** and the URL field, and makes no request. If the configured Node fails discovery or its service health checks, Advanced server settings opens and sign-in stays disabled until the user saves a working URL or **Try again** succeeds. Local use stays available.

Interactive (built on [@ui-sdk/svelte](https://www.npmjs.com/package/@ui-sdk/svelte) primitives, so keyboard, focus, and ARIA behavior come from the SDK):

- **Button** — `variant` (primary, secondary, ghost, danger, warning), `size` (sm, md, lg, icon), `type` (including `submit`), async `onclick` pending state, `bind:element` for focus management
- **Checkbox** / **CheckboxGroup** — `bind:checked` / `bind:value` for single and grouped checkboxes
- **Dialog** — Keeps the title and close button visible while long content scrolls within the viewport.
- **FormField** — Associates a control or group with its label, help, and validation errors. Pass the provided control attributes to a single input. For a group, give each option a distinct label and ID. Apps validate the form and use `focusFirstInvalid` to move focus after validation.
- **Input** / **Textarea** / **Select** — Form controls with `bind:value`, `disabled`, `readOnly`, `required`
- **Label** — Standalone label

## Styling

- **Design tokens** (`tokens.css`) — Light/dark color palette, spacing, radii as CSS custom properties with Tailwind v4 `@theme inline` mapping
- **Base styles** (`base.css`) — Element-tag rules are limited to what has no primitive: box reset, `html`/`body` viewport, `html.extension*` popup sizing, scrollbars, typography, and `:focus-visible`. All component styling lives in `@layer components` classes (`.btn*`, `.input`, `.textarea`, `.select`, `.checkbox`, `.field*`, `.table` incl. responsive stacking, `.value`) consumed by the components above. Applications should not add their own CSS files or `<style>` blocks; app-specific layout belongs in Tailwind utility classes in the markup.

## Utilities

- `cn(...inputs)` — Minimal class-merge helper (no external dependency)
- `UiSdk` — Re-export of `@ui-sdk/svelte` for future headless primitives

## UI SDK Integration

This package builds interactive components on **shadcn's UI SDK** (`@ui-sdk/core` + `@ui-sdk/svelte`):

- **Button, Checkbox, CheckboxGroup, Dialog, FormField, Input, Label, Select, Textarea** all wrap SDK primitives and style them with the shared tokens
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
