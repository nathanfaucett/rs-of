# Device client

Generated TypeScript client to list, invite, confirm, rename and remove the Nodes of an Installation, and to set their Sync Rules.

Use the built workspace package from this checkout.

## Check the service

Build from the repository root with `pnpm --filter @ofsdk/device-client build`. Start a [local Installation](../../README.md#local-backend). In a TypeScript workspace consumer, run this against the Unified URL that Portless prints. Replace the URL if it differs.

```ts
import { Configuration, DefaultApi } from "@ofsdk/device-client";

const api = new DefaultApi(
  new Configuration({ basePath: "https://unified.localhost:1355/device" })
);
const health = await api.healthRaw();
console.log(health.raw.status); // 200 when the service is healthy
```

This one-shot request leaves no client connection open. For authorized operations, configure the access token for the selected owner operation. See [OpenAPI](../../openapi/device.json). Run `pnpm --filter @ofsdk/device-client check` and `test` from the repository root.

Use a complete verified Device API base, including its mount prefix exactly once. Unified mounts this service at `/device`; Management's `/management` API is only for roles, permissions, and assignments.

Device administration uses the `idp-management` actor audience and exact Management permissions. The HTTP base is not the OAuth audience. Membership of a Node does not grant a User access to Resources.

Regenerate both client families from `openapi/device.json` with `pnpm openapi:device`. Generated decoding does not authorize an operation or imply that Storage is ready.
