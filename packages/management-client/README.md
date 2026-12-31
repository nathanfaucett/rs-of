# Management Client

Use the generated TypeScript client to call Management roles, permissions, and assignments.

Use the built workspace package from this checkout.

## Check the service

Build from the repository root with `pnpm --filter @ofsdk/management-client build`. Start a [local Installation](../../README.md#local-backend). In a TypeScript workspace consumer, run this against the Unified URL that Portless prints. Replace the URL if it differs.

```ts
import { Configuration, DefaultApi } from "@ofsdk/management-client";

const api = new DefaultApi(
  new Configuration({ basePath: "https://unified.localhost:1355/management" })
);
const health = await api.healthRaw();
console.log(health.raw.status); // 200 when the service is healthy
```

This one-shot request leaves no client connection open. For authorized operations, configure the access token for the selected owner operation. See [OpenAPI](../../openapi/management.json). Run `pnpm --filter @ofsdk/management-client check` and `test` from the repository root.
