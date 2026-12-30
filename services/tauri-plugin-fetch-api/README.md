# Tauri fetch API

This package is the JavaScript guest binding for the `tauri-plugin-fetch-api` Rust crate. Use it in a Tauri webview whose host registers the plugin and grants the required commands and URL scope.

Build from the repository root with `pnpm --filter @ofsdk/tauri-plugin-fetch-api build`. Use a local fixture that returns text with status 200:

```ts
import { fetch } from "@ofsdk/tauri-plugin-fetch-api";

const controller = new AbortController();
const response = await fetch("http://127.0.0.1:8080/health", {
  signal: controller.signal,
});
console.log(response.status, await response.text());
```

Reading the full body consumes the stream. Keep the controller and call `abort()` if the view closes before the request finishes. A browser page outside the registered Tauri host cannot invoke the plugin.

Run `pnpm --filter @ofsdk/tauri-plugin-fetch-api check` and `pnpm --filter @ofsdk/tauri-plugin-fetch-api test` from the repository root. The test command currently discovers zero tests. Use the host to check a live request.
