# Svelte Headless

Use these Svelte 5 helpers for shared UI state. Apps use them for notifications, theme, connectivity, browser storage, and return navigation.

Use the built workspace package from this checkout.

Install the [workspace dependencies](../../README.md#development) and run `pnpm --filter @ofsdk/svelte-headless build` from the repository root. Add this component to a Svelte 5 workspace app:

```svelte
<script lang="ts">
  import { isOnline } from "@ofsdk/svelte-headless";
</script>

<p>{isOnline() ? "Online" : "Offline"}</p>
```

In a browser the text follows the browser's online and offline events. This reports connectivity hints. The module owns its page-lifetime listeners. The component needs no cleanup.

Run `pnpm --filter @ofsdk/svelte-headless check` and `pnpm --filter @ofsdk/svelte-headless test` from the repository root.
