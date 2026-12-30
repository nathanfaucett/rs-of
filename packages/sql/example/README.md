# SQL browser example

Use this Svelte app to try the [SQL package](../README.md) with IndexedDB. Install the [workspace tools and dependencies](../../../README.md#development), including the Rust WASM target.

From the repository root:

```sh
pnpm --filter @ofsdk/sql build
pnpm --filter @ofsdk/sql-browser-example dev
```

Open the URL that Portless prints. Enter text and select **Add**. Reload the same URL. The record remains in the list. Keep this example on a disposable browser origin. Stop the server with Ctrl+C.

Run `pnpm --filter @ofsdk/sql-browser-example check`, `build`, and `test` from the repository root. Install Playwright Chromium and Firefox for the smoke suite. Pass `--project=chromium` to run only the Chromium cases. It checks record persistence and the response to denied IndexedDB access. It does not qualify remote synchronization.
